#!/usr/bin/python3 -I
"""Chuyển bản đúng một lần sau khi các tiến trình mượn thoát. Không gửi tín hiệu, không đọc argv."""
import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import sys

HOME = Path.home()
VERSIONS = HOME / '.local/share/ntl-versions'
TARGET = VERSIONS / '0.6.3'
NTL = TARGET / 'ntl'
OC = HOME / '.opencode/bin/opencode'
INSTALL = TARGET / 'scripts/user-install.py'
A = '7d632f92cde4d77630acda446f830b69b531332bd19b2bc8f1a8eb8867535aa7'
B = 'c98c4197c073188716de7ea4caa442f2822a81bd08b432a9a7d9eb43e01db4f9'
OPENCODE = 'bf3ddd8cf109662af4653847461b6e557dc3cf5b1595af72bfea8dbc837f9f6a'
MANAGER = '42e8d5875c10c14264e9333bf9e275e459b366bac694f61f38503c6c7731a356'


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def digest(path):
    with path.open('rb') as data:
        return hashlib.file_digest(data, 'sha256').hexdigest()


def verify(file, expected):
    require(file.resolve(strict=True) == file and file.is_file() and file.stat().st_uid == os.getuid()
            and digest(file) == expected, 'CONFLICT: tệp không còn đúng bản đã kiểm')


def wait_processes(pids):
    watched = select.poll()
    remaining = set()
    try:
        for arg in pids:
            pid, start, expected = arg.split(':')
            process = Path('/proc') / str(int(pid))
            try:
                fd = os.pidfd_open(int(pid))
            except ProcessLookupError:
                continue
            remaining.add(fd)
            require(process.stat().st_uid == os.getuid() and process.joinpath('stat').read_text().rsplit(')',1)[1].split()[19] == start
                    and digest(process/'exe') == expected, 'CONFLICT: danh tính tiến trình thay đổi')
            watched.register(fd, select.POLLIN)
        print('DEFERRED_BUSY' if remaining else 'IDLE', flush=True)
        while remaining:
            for fd, events in watched.poll():
                require(events & select.POLLIN,'Lỗi theo dõi tiến trình')
                watched.unregister(fd)
                remaining.remove(fd)
                os.close(fd)
    finally:
        for fd in remaining:
            os.close(fd)


def run(*args):
    return json.loads(subprocess.check_output([NTL, '--json', *args], cwd=HOME, timeout=150))


def opencode_running():
    for path in Path('/proc').glob('[0-9]*/comm'):
        try:
            if path.stat().st_uid == os.getuid() and path.read_text().strip() == 'opencode':
                return True
        except ProcessLookupError:
            continue
        except FileNotFoundError:
            continue
        except PermissionError:
            return True
    return False


def activate():
    verify(NTL, B); verify(INSTALL, MANAGER); verify(OC, OPENCODE)
    require(Path(shutil.which('opencode')) == OC and shutil.which('ntl') in (None,str(HOME/'.local/bin/ntl')), 'CONFLICT: PATH')
    listing = run('update','list')
    require(listing['current'] in (None,'0.6.2','0.6.3') and all(r['version'] in ('0.5.1','0.5.2','0.6.2','0.6.3') for r in listing['versions']), 'CONFLICT: phát hiện bộ khác')
    require(not run('tunnel','status')['running'] and not run('browser','status')['lease']['sessions'], 'DEFERRED_BUSY: còn người dùng')
    probe = run('opencode-check')
    checks = probe['probe']
    require(probe['status']=='READY' and checks['plugin_loaded'] and checks['cancel_disconnect'] and checks['trap_control'] and checks['trap_denied'] and checks['guarded_trap_requests']==0 and set(checks['models'])=={'ntl-web/think','ntl-web/auto'}, 'INCOMPATIBLE')
    verify(VERSIONS/'0.6.2/ntl',A)
    if listing['current'] is None:
        require(run('update','activate','0.6.2','--yes')['current']=='0.6.2','Rollback chưa sẵn sàng')
    require(run('update','activate','0.6.3','--yes')['current']=='0.6.3','Chưa kích hoạt')
    subprocess.run(['/usr/bin/python3','-I',INSTALL,'install'],check=True,timeout=30,cwd=HOME)
    launcher = HOME/'.local/bin/ntl'
    require(subprocess.check_output([launcher,'--version'],timeout=10).strip()==b'ntl 0.6.3','Launcher lỗi')
    # Never override a later explicit preference, a changed binary, or a still running server.
    if not any((HOME/'.config/opencode'/name).exists() for name in ('opencode.json','opencode.jsonc')) and not opencode_running():
        verify(OC, OPENCODE)
        subprocess.run(['/usr/bin/python3','-I',INSTALL,'enable-opencode-update'],check=True,timeout=110,cwd=HOME)
    else:
        print('KEEP_CONFIG: đang có server hoặc cấu hình global')
    print('ACTIVE 0.6.3; NATIVE_UNPROTECTED')


if __name__ == '__main__':
    os.umask(0o077)
    require(len(sys.argv)>1,'Chỉ dùng qua tác vụ chờ phiên đã nhận diện')
    wait_processes(sys.argv[1:])
    activate()
