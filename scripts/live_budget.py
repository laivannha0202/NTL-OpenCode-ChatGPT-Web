"""Durable upper-bound accounting for the V6.2.2 Web acceptance campaign."""
import fcntl
import json
import os
import secrets
import stat
import tempfile
import time
from collections import Counter
from contextlib import contextmanager
from pathlib import Path

CAP = 20
PDF_PLAN = {"auto": frozenset("abc"), "think": frozenset("c")}
STATES = {"reserved", "unknown", "sent", "not_sent"}


class BudgetError(Exception):
    pass


def state_root():
    # Ignore XDG and build location: changing profiles/builds must not start a new campaign.
    return Path.home() / ".local/state/ntl-v622"


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def atomic_json(path, value):
    fd, name = tempfile.mkstemp(prefix=f".{path.name}.", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as file:
            json.dump(value, file, ensure_ascii=False, indent=2)
            file.write("\n")
            file.flush()
            os.fsync(file.fileno())
        os.replace(name, path)
        sync_dir(path.parent)
    finally:
        Path(name).unlink(missing_ok=True)


def charged(row):
    return row["state"] != "not_sent"


def validate(data):
    try:
        if (type(data["schema"]) is not int or data["schema"] != 1 or type(data["limit"]) is not int
                or not 0 <= data["limit"] <= CAP or not isinstance(data["entries"], list)):
            raise ValueError
        ids, pdf, turns = set(), set(), set()
        sends = 0
        for row in data["entries"]:
            key = row["id"]
            if (not all(isinstance(row[k], str) and row[k] for k in ("id", "run_id", "case", "mode", "binary_sha256", "kind"))
                    or key in ids or row["mode"] not in PDF_PLAN or row["state"] not in STATES
                    or row["kind"] not in {"prompt", "control"} or type(row["at"]) is not int
                    or (row["turn"] is not None and not isinstance(row["turn"], str))):
                raise ValueError
            ids.add(key)
            sample = row["fixture"]
            if sample is not None and (row["kind"] != "prompt" or sample not in PDF_PLAN[row["mode"]]):
                raise ValueError
            if not charged(row):
                continue
            sends += 1
            if row["turn"]:
                seen = row["kind"], row["turn"]
                if seen in turns:
                    raise ValueError
                turns.add(seen)
            if sample is not None:
                item = row["mode"], sample
                if item in pdf:
                    raise ValueError
                pdf.add(item)
        if sends > CAP:
            raise ValueError
    except (KeyError, TypeError, ValueError):
        raise BudgetError("sổ ngân sách sai schema hoặc có lượt trùng; không gửi") from None
    return data


def read_budget(root):
    path = root / "budget.json"
    try:
        with path.open(encoding="utf-8") as file:
            return validate(json.load(file, object_pairs_hook=unique_object))
    except FileNotFoundError:
        # Never silently create a replacement after a campaign already had a ledger.
        if (root / "initialized").exists() or (root / "runs").exists():
            raise BudgetError("mất sổ ngân sách của đợt thử; không tạo sổ thay thế") from None
        return {"schema": 1, "limit": CAP, "entries": []}
    except (OSError, ValueError):
        raise BudgetError("không đọc được sổ ngân sách; không gửi") from None


def unique_object(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("duplicate fields")
    return obj


def summary(data):
    used = sum(map(charged, data["entries"]))
    states = Counter(row["state"] for row in data["entries"])
    pdf = {m: sorted(row["fixture"] for row in data["entries"] if row["mode"] == m and row["fixture"] and charged(row))
           for m in PDF_PLAN}
    return {"schema": data["schema"], "limit": data["limit"], "charged": used, "remaining": max(0, data["limit"] - used),
            "sent_observed": states["sent"], "possibly_sent": states["reserved"] + states["unknown"], "pdf": pdf}


class Ledger:
    def __init__(self, root, data):
        self.root, self.data = root, data

    @staticmethod
    @contextmanager
    def locked(root):
        root.mkdir(parents=True, exist_ok=True, mode=0o700)
        meta = root.lstat()
        if not stat.S_ISDIR(meta.st_mode) or meta.st_uid != os.getuid() or meta.st_mode & 0o077:
            raise BudgetError("thư mục sổ không thuộc người dùng hoặc không riêng tư")
        fd = os.open(root / "lock", os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
        with os.fdopen(fd, "rb+") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise BudgetError("một lần thử khác đang giữ khóa ngân sách") from None
            data = read_budget(root)
            book = Ledger(root, data)
            if not (root / "initialized").exists():
                book.save()
                atomic_json(root / "initialized", {"schema": 1})
                sync_dir(root.parent)
            yield book

    def save(self):
        atomic_json(self.root / "budget.json", validate(self.data))

    def lower_limit(self, limit):
        if limit is None:
            return
        if not 0 <= limit <= self.data["limit"]:
            raise BudgetError("không được tăng trần ngân sách đã lưu")
        if limit != self.data["limit"]:
            self.data["limit"] = limit
            self.save()

    def check_case(self, case, modes, binary, fixture, needed):
        for row in self.data["entries"]:
            if not charged(row) or row["mode"] not in modes or (fixture is None and row["case"] != case):
                continue
            if fixture is not None and fixture != row["fixture"]:
                continue
            if fixture is not None or row["binary_sha256"] == binary or row["state"] in {"reserved", "unknown"}:
                raise BudgetError("ca này đã gửi hoặc có thể đã gửi; chỉ đọc bằng chứng, không gửi lại")
        if needed > summary(self.data)["remaining"]:
            raise BudgetError("không còn đủ ngân sách cho ca này")

    def reserve(self, *, run_id, case, mode, binary_sha256, fixture=None, control=False):
        capacity = summary(self.data)
        if mode not in PDF_PLAN:
            raise BudgetError("không có chế độ này trong ngân sách")
        if fixture is not None and (fixture not in PDF_PLAN[mode] or fixture in capacity["pdf"][mode]):
            raise BudgetError("mẫu PDF không thuộc kế hoạch hoặc đã được dùng/có thể đã gửi")
        if 1 + control > capacity["remaining"]:
            raise BudgetError("không còn đủ ngân sách trước khi nhấn Enter")
        ids = []
        for kind in ("prompt", "control") if control else ("prompt",):
            key = secrets.token_hex(12)
            ids.append(key)
            self.data["entries"].append({"id": key, "run_id": run_id, "case": case, "mode": mode, "binary_sha256": binary_sha256,
                                         "fixture": fixture if kind == "prompt" else None, "kind": kind, "at": int(time.time()),
                                         "state": "reserved", "turn": None})
        self.save()
        return ids

    def resolve(self, ids, *, turn, prompt, control):
        for row in self.data["entries"]:
            if row["id"] in ids:
                if row["state"] != "reserved":
                    raise BudgetError("không được sửa một lượt đã đối soát")
                row["state"] = prompt if row["kind"] == "prompt" else control
                row["turn"] = turn
        self.save()
