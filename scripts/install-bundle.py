#!/usr/bin/python3 -I
"""Cài từ bộ đã xác minh. Mặc định chỉ stage; không tự dừng tunnel hay thay chính sách OpenCode."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / 'ntl'
VERSIONS = Path.home() / '.local/share/ntl-versions'


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def digest(file):
    require(file.is_file() and not file.is_symlink() and file.stat().st_nlink == 1, 'Không nhận liên kết')
    with file.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def call(*args, binary=BIN):
    done = subprocess.run([binary, '--json', *args], capture_output=True, timeout=240)
    if done.returncode:
        error = json.loads(done.stdout) if done.stdout else {}
        if error.get('error') == 'BUSY':
            print('DEFERRED_BUSY: giữ nguyên phiên hiện tại; thử lại sau khi phiên cũ kết thúc.', file=sys.stderr)
            raise SystemExit(75)
        raise SystemExit(f"{error.get('error', 'FAILED')}: {error.get('message', args[0])}")
    return json.loads(done.stdout)


def version(text):
    require(re.fullmatch(r'(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}', text), 'Chỉ dùng bản stable')
    return tuple(map(int, text.split('.')))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archive', type=Path)
    parser.add_argument('--local-sha256', help='Chỉ cho bản tự build đã nghiệm thu tại máy. Nếu bỏ trống phải xác minh chữ ký.')
    parser.add_argument('--activate', action='store_true', help='Kích hoạt khi đã nghiệm thu và rảnh, cài launcher')
    args = parser.parse_args()
    build = json.loads((ROOT/'BUILD.json').read_bytes())
    target = build['version']
    number = version(target)
    require(build['name']=='ntl' and build['target']=='x86_64-unknown-linux-gnu', 'Sai nền tảng')
    require(args.archive.stat().st_size <= 256 << 20, 'Gói quá lớn')
    checksum = digest(args.archive)
    if args.local_sha256 is not None:
        require(checksum == args.local_sha256, 'Sai SHA256 gói tự build')
    os.umask(0o077)
    require(VERSIONS.resolve() == VERSIONS, 'Thư mục phiên bản là liên kết')
    VERSIONS.mkdir(mode=0o700, parents=True, exist_ok=True)
    require(VERSIONS.stat().st_uid == os.getuid() and not VERSIONS.stat().st_mode & 0o077, 'Cần thư mục phiên bản riêng tư')
    with os.fdopen(os.open(VERSIONS/'install-bundle.lock', os.O_WRONLY|os.O_CREAT|os.O_NOFOLLOW, 0o600), 'w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        before = call('update','list')
        old = before['current']
        require(not old or version(old) <= number, 'Không tự hạ phiên bản')
        stage = call('update','stage',args.archive,*(['--unsigned'] if args.local_sha256 else []))
        installed = VERSIONS/target/'ntl'
        require(stage['version']==target and stage['package_sha256']==checksum and
                stage['sha256']==digest(BIN)==digest(installed), 'Bộ stage khác gói vừa kiểm')
        print('STAGED',target,flush=True)
        if not args.activate:
            return
        if old is None:
            require(not os.path.lexists(Path.home()/'.local/bin/ntl'),
                    'UNMANAGED: giữ lệnh cũ; xác minh bản cũ và chuẩn bị đường lui trước khi kích hoạt')
        else:
            source = VERSIONS/old
            record = json.loads((source/'STAGED.json').read_bytes())
            require(digest(source/'ntl') == record['binary_sha256'], 'Không xác minh được bản dự phòng')
        probe = call('opencode-check')
        checks = probe.get('probe', {})
        require(probe['status']=='READY' and checks.get('plugin_loaded') and checks.get('trap_control')
                and checks.get('trap_denied') and checks.get('guarded_trap_requests')==0
                and checks.get('cancel_disconnect') and checks.get('image_input')
                and set(checks.get('models',[]))=={'ntl-web/auto','ntl-web/think'},
                'INCOMPATIBLE: chưa qua rào OpenCode')
        require(call('update','list')['current']==old, 'Phiên bản đã đổi trong lúc kiểm')
        call('update','activate',target,'--yes','--install')
        try:
            active = VERSIONS/'current/ntl'
            require(active.samefile(installed), 'Phiên bản vừa đổi')
            require(subprocess.check_output([Path.home()/'.local/bin/ntl','--version'],timeout=10).decode().strip()==f'ntl {target}', 'Launcher sai bản')
        except (SystemExit, OSError, subprocess.SubprocessError, ValueError):
            if old and old!=target and call('update','list')['current']==target:
                call('update','rollback','--yes')
            raise
        print('ACTIVE',target,'— dùng ntl go auto; không đăng ký provider trong opencode chung')


if __name__ == '__main__':
    main()
