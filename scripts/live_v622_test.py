#!/usr/bin/env python3
"""Focused FIX-04/budget regression tests: no Web, desktop, or real profile."""
import contextlib
import io
import json
import os
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import patch

import live_v622 as live
from candidate import sha
from cases import record
from live_budget import BudgetError, Ledger, read_budget, summary
from live_preflight import alias, dispatched, mcp_children, mode_issues, route_ready, tunnel_identity


def mode(name, **overrides):
    row = {"mode": name, "in_models": True, "manual": "AVAILABLE", "account_access": "available", "mode_expires_at": 500,
           "dispatch": "AUTO_DEFAULT_REQUESTED" if name == "auto" else "PER_TURN_PROOF_REQUIRED"}
    return {**row, **overrides}


class Modes(unittest.TestCase):
    def test_only_the_required_mode_governs_readiness(self):
        a = mode("auto")
        t = mode("think")
        self.assertEqual(mode_issues([a], ["auto"], 100), [])
        self.assertEqual(mode_issues([t], ["think"], 100), [])
        self.assertEqual(mode_issues([t], ["auto"], 100), ["MODE_MISSING:auto"])
        self.assertEqual(mode_issues([a], ["auto", "think"], 100), ["MODE_MISSING:think"])
        self.assertEqual(mode_issues([a, t], ["auto", "think"], 100), [])

    def test_expired_unavailable_and_offered_only(self):
        a = mode("auto")
        expired = mode("think", mode_expires_at=90, in_models=False, dispatch="WAITING_FOR_THINK")
        self.assertEqual(mode_issues([a, expired], ["auto"], 100), [])
        self.assertEqual(mode_issues([a, expired], ["think"], 100), ["MODE_EXPIRED:think", "WAITING_FOR_THINK:think"])
        self.assertEqual(mode_issues([mode("think", dispatch="WAITING_FOR_THINK")], ["think"], 100), ["WAITING_FOR_THINK:think"])
        self.assertEqual(mode_issues([mode("auto", account_access="unavailable")], ["auto"], 100), ["MODE_UNAVAILABLE:auto"])
        self.assertEqual(mode_issues([mode("auto", in_models=False)], ["auto"], 100), [], "default Auto is not a historical mode attestation")

    def test_empty_unknown_duplicate_and_missing_dispatch(self):
        a = mode("auto")
        self.assertEqual(mode_issues([], ["auto"], 100), ["MODE_LIST_EMPTY_OR_INVALID"])
        self.assertEqual(mode_issues([a, mode("other")], ["auto"], 100), ["MODE_LIST_INVALID_ID"])
        self.assertEqual(mode_issues([a, a], ["auto"], 100), ["MODE_LIST_INVALID_ID"])
        self.assertEqual(mode_issues([a], ["other"], 100), ["INVALID_REQUIRED_MODE"])
        self.assertEqual(mode_issues([mode("auto", dispatch=None)], ["auto"], 100), ["DISPATCH_STATE_UNKNOWN:auto"])

    def test_proof_rejects_mock_or_stale_cross_turn_receipt(self):
        facts = {"requested_mode": "auto", "route_mode": "auto", "turn_id": "same", "link_generation": 7,
                 "mode_source": "UNKNOWN", "state_at_dispatch": "AUTO_DEFAULT_REQUESTED", "send_path": "UI_MESSAGE_ACTIVE",
                 "send_receipt": "accepted", "observation_time": 100}
        link = {"mode": "auto", "mock": False, "profile_alias": "ntl-profile", "conversation_bound": True,
                "link_generation": 7, "mode_facts": facts}
        self.assertTrue(dispatched(link, {"id": "same"}, "auto", alias("ntl-profile")))
        for wrong in ({"mock": True}, {"mock": None}, {"conversation_bound": False}, {"link_generation": 8}, {"profile_alias": "another"}):
            self.assertFalse(dispatched({**link, **wrong}, {"id": "same"}, "auto", alias("ntl-profile")))
        self.assertFalse(dispatched(link, {"id": "old"}, "auto", alias("ntl-profile")))
        simulated = {**link, "mode_facts": {**facts, "mode_source": "SIMULATED_HOST"}}
        self.assertFalse(dispatched(simulated, {"id": "same"}, "auto", alias("ntl-profile")))
        self.assertFalse(dispatched(link, {"id": "same"}, "think", alias("ntl-profile")))


    def test_confirmed_auto_is_one_control_without_a_second_post(self):
        facts = dict(requested_mode="auto", route_mode="auto", mode_source="UNKNOWN", turn_id="x", link_generation=2,
                     send_path="MCP_PAIR_CONFIRM", delivery_state="ANSWERED", observation_time=90, state_at_dispatch="AUTO_DEFAULT_REQUESTED")
        link = dict(mock=False, conversation_bound=True, pairing_receipt="CARD_OPENED", profile_alias="a", mode="auto",
                    mode_facts=facts, link_generation=2)
        turn = dict(id="x", state="ANSWERED", trail=[[s, 100] for s in ("QUEUED","DELIVERED","DELIVERY_UNKNOWN","STARTED","ANSWERED")])
        self.assertTrue(dispatched(link, turn, "auto", alias("a")))
        self.assertFalse(dispatched(link, dict(turn, state="DELIVERY_UNKNOWN"), "auto", alias("a")))
        self.assertFalse(dispatched(link, dict(turn, trail=turn["trail"]+[["SENT",101]]), "auto", alias("a")))
        self.assertFalse(dispatched(dict(link, pairing_receipt=None), turn, "auto", alias("a")))


class Budget(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "state"

    @staticmethod
    def reserve(book, case="ui", mode_="auto", fixture=None, control=False, binary="build-a"):
        return book.reserve(run_id="run", case=case, mode=mode_, binary_sha256=binary, fixture=fixture, control=control)

    def test_status_no_creation_and_lock_exclusive(self):
        self.assertEqual(summary(read_budget(self.root))["remaining"], 20)
        self.assertFalse(self.root.exists())
        with Ledger.locked(self.root):
            with self.assertRaises(BudgetError), Ledger.locked(self.root):
                self.fail("second test process must not send")

    def test_crash_before_receipt_still_charged_across_builds(self):
        with Ledger.locked(self.root) as book:
            self.reserve(book, control=True)
        with Ledger.locked(self.root) as book:
            self.assertEqual(summary(book.data)["possibly_sent"], 2)
            with self.assertRaisesRegex(BudgetError, "có thể đã gửi"):
                book.check_case("ui", ("auto",), "build-b", None, 2)
            keys = self.reserve(book, case="read", control=True)
            book.resolve(keys, turn="other", prompt="sent", control="not_sent")
        counted = summary(read_budget(self.root))
        self.assertEqual((counted["charged"], counted["sent_observed"], counted["possibly_sent"]), (3, 1, 2))

    def test_tightened_limit_and_pdf_plan_cannot_restart(self):
        with Ledger.locked(self.root) as book:
            book.lower_limit(5)
            for fixture in "abc":
                self.reserve(book, "pdf", "auto", fixture)
            self.reserve(book, "pdf", "think", "c")
            self.reserve(book, "read")
        with Ledger.locked(self.root) as book:
            with self.assertRaisesRegex(BudgetError, "tăng trần"):
                book.lower_limit(6)
            for mode_, fixture in [("think", "a"), ("auto", "c"), ("think", "c")]:
                with self.assertRaisesRegex(BudgetError, "PDF"):
                    self.reserve(book, "pdf", mode_, fixture, binary="build-c")
            with self.assertRaisesRegex(BudgetError, "ngân sách"):
                self.reserve(book, "new-case")
            self.assertEqual(summary(book.data)["pdf"], {"auto": ["a", "b", "c"], "think": ["c"]})

    def test_paired_route_cannot_reuse_a_pdf_reserved_on_cold_start(self):
        with Ledger.locked(self.root) as book:
            self.reserve(book, "pdf", "auto", "a")
            with self.assertRaises(BudgetError):
                book.check_case("paired-pdf", ("auto",), "other-build", "a", 2)
            book.check_case("paired-pdf", ("auto",), "other-build", "b", 2)

    def test_resumed_composer_must_be_empty_and_show_the_expected_route(self):
        screen = "history [Image 1]\n┃\n┃\n┃\n┃ Build · GPT Web Free Auto"
        self.assertTrue(live.empty_composer(screen, "auto"))
        self.assertFalse(live.empty_composer(screen, "think"))
        self.assertFalse(live.empty_composer(screen.replace("┃\n", "┃ nháp\n", 1), "auto"))
        self.assertFalse(live.empty_composer(screen.replace("history", "┃ nháp"), "auto"))

    def test_hard_cap_and_missing_or_damaged_ledger_fail_closed(self):
        with Ledger.locked(self.root) as book:
            for _ in range(10):
                self.reserve(book, control=True)
            with self.assertRaises(BudgetError):
                self.reserve(book)
        self.assertEqual(summary(read_budget(self.root))["charged"], 20)
        path = self.root / "budget.json"
        path.write_text('{"schema":1,"schema":1,"limit":20,"entries":[]}')
        with self.assertRaises(BudgetError):
            read_budget(self.root)
        path.unlink()
        with self.assertRaisesRegex(BudgetError, "mất sổ"):
            with Ledger.locked(self.root):
                self.fail("missing campaign ledger must never be reset")


class Transport(unittest.TestCase):
    def test_pid_lineage_and_mcp_provenance(self):
        with tempfile.TemporaryDirectory() as tmp:
            proc = Path(tmp)
            binary = proc / "ntl"
            binary.write_bytes(b"candidate")
            digest = sha(binary)
            def child(pid, ppid, started, args, executable):
                path = proc / str(pid)
                path.mkdir()
                (path / "stat").write_text(f"{pid} (a ) b) S {ppid} " + "0 " * 17 + str(started))
                (path / "cmdline").write_bytes(b"\0".join(os.fsencode(arg) for arg in args) + b"\0")
                (path / "exe").write_bytes(executable)
                return path
            arguments = ["tunnel-client", "run", "--mcp.command", f'"{binary}" mcp serve --web']
            parent = child(31, 1, 101, arguments, b"parent")
            child(32, 31, 102, [binary, "mcp", "serve", "--web"], b"candidate")
            child(33, 1, 103, [binary, "mcp", "serve", "--web"], b"unrelated")
            good = {"pid": 31, "ready": True, "configured": True, "other_build": False, "stalled": False,
                    "polled_at": int(time.time()), "openai_answers": [200]}
            generation = tunnel_identity(good, binary, digest, proc)
            self.assertEqual(generation, (31, 101))
            self.assertEqual(mcp_children(generation, proc), {digest})
            self.assertIsNone(tunnel_identity({**good, "openai_answers": [403]}, binary, digest, proc))
            self.assertIsNone(tunnel_identity({**good, "polled_at": 1}, binary, digest, proc))
            child(34, 31, 104, [binary, "mcp", "serve", "--web", "--mock"], b"candidate")
            self.assertEqual(mcp_children(generation, proc), {digest, "NON_REAL_MCP"})
            self.assertEqual(mcp_children((31, 999), proc), set())
            (parent / "cmdline").write_bytes(b"\0".join(os.fsencode(a) for a in [*arguments, "--control-plane.base-url=http://127.0.0.1"]))
            self.assertIsNone(tunnel_identity(good, binary, digest, proc))


class CLI(unittest.TestCase):
    @staticmethod
    def statuses():
        return {
            ("browser", "status"): {"login": "USER_CONFIRMED", "account": "free", "profile": "fixture", "custom_mcp": "tunnel", "confirmed_by": "user_observed", "running": False},
            ("tunnel", "status"): {},
            ("opencode-status",): {"status": "READY", "last_check": {}},
            ("modes",): {"modes": [mode("auto")], "relay": [{"mock": False, "conversation_bound": True, "card": "closed", "chat_saved": True,
                                                               "profile_alias": "ntl-fixture", "turn": "STARTED", "pending": False, "can_begin_chat": True}]},
        }

    def test_unrelated_guard_login_and_mock_fail_even_with_auto(self):
        state = self.statuses()
        def call(_, *args):
            return state[args]
        def preflight():
            return route_ready(Path("/ntl"), "candidate", ["auto"], "protected", call=call,
                               identity=lambda *_: (1, 1), children=lambda _: {"candidate"})[0]
        self.assertEqual(preflight(), [])
        state[("browser", "status")]["login"] = "LOGIN_REQUIRED"
        state[("opencode-status",)]["status"] = "CHECK_REQUIRED"
        state[("modes",)]["relay"][0]["mock"] = True
        self.assertEqual(set(preflight()), {"NEEDS_LOGIN_OR_FREE_ATTESTATION", "OPENCODE_COMPAT_CHECK_REQUIRED", "REAL_PROFILE_CARD_UNVERIFIED"})

    def test_saved_card_needs_bootstrap_capability_and_true_pending_blocks(self):
        state = self.statuses()
        def preflight():
            return route_ready(Path("/ntl"), "candidate", ["auto"], "protected", call=lambda _, *args: state[args],
                               identity=lambda *_: (1, 1), children=lambda _: {"candidate"})[0]
        link = state[("modes",)]["relay"][0]
        link["can_begin_chat"] = False
        self.assertEqual(preflight(), ["HOST_BOOTSTRAP_UNVERIFIED"])
        link.update(can_begin_chat=True, pending=True)
        self.assertEqual(preflight(), ["PROFILE_BUSY_OR_DELIVERY_UNKNOWN"])

    def test_status_and_failed_dry_run_never_create_state_or_start_transport(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "state"
            dummy = {"binary_sha256": "build", "source_sha": "a" * 40, "version": "ntl 0.6.4", "parts_sha256": {"live_tests": "test"}}
            output = io.StringIO()
            with patch.object(live, "state_root", return_value=root), patch.object(live, "manifest_for", return_value=dummy), contextlib.redirect_stdout(output):
                with patch.object(live, "route_ready", side_effect=AssertionError("status must not invoke ntl")):
                    self.assertEqual(live.main(["--status"]), 0)
                with patch.object(live, "route_ready", return_value=(["MODE_MISSING:think"], {}, None)):
                    self.assertEqual(live.main(["--dry-run", "--mode", "think", "read"]), 6)
            self.assertFalse(root.exists())
            self.assertEqual(json.loads(output.getvalue().splitlines()[-1])["result"], "BLOCKED")

    def test_prepare_ui_without_tunnel_and_resume_budget_gate(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "state"
            dummy = {"binary_sha256": "build", "source_sha": "a" * 40, "version": "ntl 0.6.4", "parts_sha256": {"live_tests": "test"}}
            with patch.object(live, "state_root", return_value=root), patch.object(live, "manifest_for", return_value=dummy), contextlib.redirect_stdout(io.StringIO()):
                fail_if_product = AssertionError("fixture creation must not access product")
                with patch.object(live, "route_ready", side_effect=fail_if_product), patch.object(live, "product_state", side_effect=fail_if_product):
                    self.assertEqual(live.main(["--prepare", "ui"]), 0)
                prepared, = (root / "runs").iterdir()
                self.assertTrue((prepared / "repo-1/trang/index.html").is_file())
                with Ledger.locked(root) as book:
                    Budget.reserve(book, control=True, binary=dummy["binary_sha256"])
                with patch.object(live, "route_ready", return_value=([], {"browser_running": False}, (1, 1))), patch.object(live, "ui_case", side_effect=AssertionError("must not resend")):
                    self.assertEqual(live.main(["--resume", prepared.name]), 1)
                rows = [row for path in (root / "runs").glob("*/results.json") for row in json.loads(path.read_text())]
                self.assertEqual({row["result"] for row in rows}, {"NOT_RUN"})
                self.assertTrue(any("có thể đã gửi" in row["why"] for row in rows))


class RecordedResult(unittest.TextTestResult):
    def addSuccess(self, test):
        super().addSuccess(test)
        record("PASS", f"FIX-04 {test.id().rsplit('.', 1)[-1]}")

    def addFailure(self, test, err):
        super().addFailure(test, err)
        record("FAIL", f"FIX-04 {test.id().rsplit('.', 1)[-1]}")

    def addError(self, test, err):
        super().addError(test, err)
        record("FAIL", f"FIX-04 {test.id().rsplit('.', 1)[-1]}")

    def addSkip(self, test, reason):
        super().addSkip(test, reason)
        record("SKIPPED", f"FIX-04 {test.id().rsplit('.', 1)[-1]}")


if __name__ == "__main__":
    unittest.main(testRunner=unittest.TextTestRunner(resultclass=RecordedResult))
