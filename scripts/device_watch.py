#!/usr/bin/python3 -I
"""Ghi chuyển trạng thái tại máy, không điều khiển hệ thống hoặc gửi tin Web.

Ví dụ: scripts/device_watch.py --seconds 720 > thiet-bi.jsonl
Ctrl+C để dừng sớm. UNKNOWN nghĩa là không thể quan sát, không phải đã mở khóa.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import time


def locked():
    session = os.environ.get('XDG_SESSION_ID') or 'self'
    try:
        result = subprocess.run(['/usr/bin/loginctl', 'show-session', session, '-p', 'LockedHint', '--value'],
                                timeout=2, capture_output=True, text=True)
    except (OSError, subprocess.TimeoutExpired):
        return 'UNKNOWN'
    return {'yes': 'LOCKED', 'no': 'UNLOCKED'}.get(result.stdout.strip(), 'UNKNOWN') if not result.returncode else 'UNKNOWN'


def interfaces():
    # Link states, not proof of Internet connectivity. No device names or addresses in the log.
    try:
        states = [p.read_text().strip() for p in Path('/sys/class/net').glob('*/operstate') if p.parent.name != 'lo']
    except OSError:
        return 'UNKNOWN'
    if 'up' in states:
        return 'LINK_UP'
    return 'LINK_DOWN' if states and set(states) <= {'down', 'notpresent', 'lowerlayerdown'} else 'UNKNOWN'


def sample():
    awake = time.monotonic()
    boot = time.clock_gettime(time.CLOCK_BOOTTIME)
    return boot, boot - awake, locked(), interfaces()


def observe(duration):
    first, slept, lock, link = sample()
    def log(event, at, **fields):
        print(json.dumps(dict(event=event, elapsed_s=round(at-first, 3), locked=lock, network=link, **fields)), flush=True)
    log('START', first)
    at = first
    try:
        while at < first + duration:
            time.sleep(min(2, max(0, first + duration - time.clock_gettime(time.CLOCK_BOOTTIME))))
            old = lock, link
            at, suspended, lock, link = sample()
            if suspended - slept > 1:
                log('RESUME_OBSERVED', at, suspend_s=round(suspended-slept, 3))
            if old != (lock, link):
                log('CHANGE', at)
            slept = suspended
    except KeyboardInterrupt:
        pass
    log('STOP', time.clock_gettime(time.CLOCK_BOOTTIME))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--seconds', type=int, default=720)
    args = parser.parse_args()
    if not 0 <= args.seconds <= 86400:
        parser.error('0–86400 giây')
    observe(args.seconds)
