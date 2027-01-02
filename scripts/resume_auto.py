#!/usr/bin/env python3
"""Nối lại đúng ca Auto UI chưa gửi; không thay hoặc dừng tunnel của người dùng."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from types import SimpleNamespace

sys.dont_write_bytecode = True
import live_v622 as live
from live_budget import BudgetError, Ledger, read_budget, state_root, unique_object


def read(path):
    return json.loads(path.read_bytes(), object_pairs_hook=unique_object)


def fixture(folder, prior):
    repo = folder / 'repo-1'
    live.require(folder.resolve() == folder and repo.resolve() == repo and list(prior['repos']) == ['repo-1'], 'FIXTURE_CHANGED')
    live.expected_repo(SimpleNamespace(folder=folder, meta=prior), repo)
    # No extra tracked, ignored or untracked inputs, even if run.json was changed too.
    expected = set(live.v6.PAGE) | {'ghi-chu.txt'}
    files = {str(f.relative_to(repo)) for f in repo.rglob('*') if f.relative_to(repo).parts[0] != '.git'
             and (f.is_symlink() or not f.is_dir())}
    live.require(files == expected, 'FIXTURE_CHANGED')
    for name in expected:
        f = repo / name
        live.require(f.is_file() and not f.is_symlink() and f.stat().st_size < 1 << 20, 'FIXTURE_CHANGED')
        data = f.read_bytes()
        if name == 'ghi-chu.txt':
            live.require(re.fullmatch(rb'ma: [a-f0-9]{12}\n', data), 'FIXTURE_CHANGED')
        else:
            live.require(data == live.v6.PAGE[name].encode(), 'FIXTURE_CHANGED')
    return repo


def decision(problems, initial, profile, tunnel):
    live.require(profile and initial.get('profile_alias') == profile, 'PROFILE_CHANGED')
    live.require(initial.get('browser_running') is False, 'BRAVE_COLD_STATE_REQUIRED')
    lease = tunnel.get('lease') or {}
    live.require(type(lease.get('sessions')) is int and lease['sessions'] == 0, 'DEFERRED_BUSY')
    if not problems:
        live.require(initial.get('mcp_candidate_transport') is True and tunnel.get('running') is True
                     and tunnel.get('other_build') is False and tunnel.get('ready') is True, 'TUNNEL_CANDIDATE_UNVERIFIED')
        return 'READY'
    live.require(problems == ['TUNNEL_CANDIDATE_UNVERIFIED'], '; '.join(problems))
    if tunnel.get('running') is True and lease.get('ownership') == 'BORROWED':
        raise live.Blocked('DEFERRED_BUSY: tunnel mượn, không đổi binary hoặc dừng phiên')
    live.require(tunnel.get('running') is False and tunnel.get('configured') is True
                 and lease.get('ownership') == 'NONE', 'TUNNEL_CANDIDATE_UNVERIFIED')
    return 'COLD'


def warm(binary, repo):
    # Use the existing leased lifecycle, not `tunnel start`, which may replace a borrowed process.
    live.require(live.query(binary, repo, 'init', '--test', 'unit=python3 -m unittest discover -s tests -v')
                 .get('project', {}).get('workspace_id') == live.workspace(repo), 'REPO_INIT_FAILED')
    result = subprocess.run([binary, 'open', '--web', '--no-browser', '--trial', 'auto', '--yes', '--', 'models'],
                            cwd=repo, stdin=subprocess.DEVNULL, capture_output=True, timeout=150)
    live.require(result.returncode == 0 and b'ntl-web/auto' in result.stdout, 'GUARDED_START_FAILED')


def resume(args):
    root = state_root()
    manifest = live.manifest_for(args)
    prior = live.resume_metadata(root, args, manifest)
    live.require(prior['case'] == 'ui' and prior['source_sha'] == manifest['source_sha'], 'RESUME_IDENTITY_MISMATCH')
    folder = root / 'runs' / args.resume
    rows = read(folder / 'results.json')
    live.require(len(rows) == 1 and rows[0]['result'] == 'BLOCKED' and rows[0]['run_id'] == args.resume
                 and rows[0]['why'] == 'TUNNEL_CANDIDATE_UNVERIFIED' and rows[0]['turns'] == [], 'NOT_A_BLOCKED_UI_RUN')
    profile = rows[0]['profile_alias']
    repo = fixture(folder, prior)

    def inspect(book):
        issues, initial, _, available = live.checks(args, manifest, 'ui', None, book)
        live.require(available, 'BUDGET_OR_REPLAY_BLOCKED')
        return decision(issues, initial, profile, live.query(args.ntl, None, 'tunnel', 'status'))

    if args.dry_run:
        print(inspect(Ledger(root, read_budget(root))))
        return 0
    with Ledger.locked(root) as book:
        if inspect(book) == 'COLD':
            warm(args.ntl, repo)
            live.require(inspect(book) == 'READY', 'TUNNEL_NOT_READY_OR_STOPPED')
    # The release harness re-acquires the lock and repeats budget, fixture and transport checks.
    return live.main(['--ntl', str(args.ntl), '--manifest', str(args.manifest), '--terminal', args.terminal,
                      '--mode', 'auto', '--resume', args.resume])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('resume', help='ID lần thử Auto UI bị chặn trước khi gửi')
    parser.add_argument('--bundle', type=Path, default=live.ROOT.parent / 'ban-giao-v6-2-2')
    parser.add_argument('--dry-run', action='store_true', help='không mở, không cấp quyền, không gửi')
    parser.set_defaults(mode='auto', terminal='xfce', route='protected', fixture=None, cases=[])
    args = parser.parse_args()
    try:
        args.manifest = args.bundle.resolve(strict=True) / 'candidate.json'
        args.ntl = args.manifest.parent / 'ntl-0.6.4-linux-x86_64' / 'ntl'
        os.chdir(args.manifest.parent)
        return resume(args)
    except (live.Blocked, BudgetError) as exc:
        print(f'BLOCKED: {exc}', file=sys.stderr)
    except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError) as exc:
        print(f'BLOCKED: {type(exc).__name__}', file=sys.stderr)
    return 6


if __name__ == '__main__':
    raise SystemExit(main())
