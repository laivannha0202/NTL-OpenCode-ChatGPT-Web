#!/usr/bin/python3 -I
"""Cài lối mở đã cách ly. Không đăng ký provider trong server OpenCode dùng chung."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tempfile

HOME = Path.home()


def xdg(variable, fallback):
    for key in ('NTL_' + variable, variable):
        if (value := Path(os.environ.get(key, ''))).is_absolute():
            return value
    return HOME / fallback


CONFIG = xdg('XDG_CONFIG_HOME', '.config')
STATE = xdg('XDG_STATE_HOME', '.local/state') / 'ntl-launcher'
VERSIONS = HOME / '.local/share/ntl-versions'
RECORD = STATE / 'ownership.json'


def check(condition, message):
    if not condition:
        raise SystemExit(message)


def private_parent(path):
    check(path.is_absolute(), 'Cần đường dẫn tuyệt đối')
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    parent = path.parent
    check(parent.resolve() == parent and parent.stat().st_uid == os.getuid() and not parent.stat().st_mode & 0o002,
          'Không xác minh được chủ thư mục')


def read(path):
    private_parent(path)
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except FileNotFoundError:
        return None
    with os.fdopen(fd, 'rb') as stream:
        info = os.fstat(fd)
        check(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid() and info.st_nlink == 1 and info.st_size <= 2**20,
              'Không ghi tệp lạ, tệp lớn hoặc tệp có nhiều liên kết')
        return stream.read(2**20 + 1)


def replace(path, before, after, mode=0o600):
    if before == after:
        return
    private_parent(path)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        name = Path(tmp.name)
        try:
            if after is not None:
                os.fchmod(tmp.fileno(), mode)
                tmp.write(after)
                tmp.flush()
                os.fsync(tmp.fileno())
            check(read(path) == before, 'CONFLICT: tệp vừa thay đổi')
            if after is None:
                path.unlink()
            else:
                name.replace(path)
            fd = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(fd)
            finally:
                os.close(fd)
            check(read(path) == after, 'Không đọc lại được thay đổi')
        finally:
            name.unlink(missing_ok=True)


# Tokenize strings first, so URLs and comment-like text inside strings are opaque. Keep offsets.
TOKEN = re.compile(r'"(?:[^"\\]|\\.)*"|//[^\r\n]*|/\*.*?\*/|,|[^"/,]+|.', re.S)


def unique(pairs):
    result = dict(pairs)
    check(len(result) == len(pairs), 'JSONC: khóa trùng')
    return result


def parse(text, jsonc):
    def mask(m):
        token = m[0]
        return ' ' * len(token) if token.startswith(('//', '/*')) else token
    clean = TOKEN.sub(mask, text) if jsonc else text
    if jsonc:
        clean = TOKEN.sub(lambda m: ' ' if m[0] == ',' and re.match(r'\s*[}\]]', clean[m.end():]) else m[0], clean)
    decoder = json.JSONDecoder(object_pairs_hook=unique, parse_constant=lambda _: check(False, 'JSON không hợp lệ'))
    data = decoder.decode(clean)
    check(isinstance(data, dict), 'Cần đối tượng cấu hình')
    pos = clean.index('{') + 1
    skip = lambda i: re.compile(r'\s*').match(clean, i).end()
    fields = {}
    for key in data:
        start = skip(pos)
        _, end = decoder.raw_decode(clean, start)
        value = skip(skip(end) + 1)
        _, end = decoder.raw_decode(clean, value)
        fields[key] = (start, value, end)
        pos = skip(end) + 1
    return data, fields, clean


def configure(record, remove):
    folder = CONFIG / 'opencode'
    paths = [folder / name for name in ('opencode.json', 'opencode.jsonc')]
    found = [p for p in paths if p.exists() or p.is_symlink()]
    check(len(found) <= 1, 'Có hai cấu hình global; không tự chọn')
    path = next(iter(found), paths[0])
    saved = record.get('update')
    if remove and not saved:
        return
    if saved and str(path) != saved['path']:
        raise SystemExit('Tên cấu hình đã đổi; giữ nguyên')
    before = read(path)
    text = ('{}\n' if before is None else before.decode())
    data, fields, clean = parse(text, path == paths[1])
    current = data.get('update')
    check('update' not in data or current in ('notify', 'auto', 'disable'), 'Giá trị update không hợp lệ')
    if saved and current != 'auto':
        print('KEEP_MODIFIED: update')
        return
    if not remove and current == 'auto':
        print('UNCHANGED: update')
        return
    if remove:
        backup = read(STATE / saved['backup'])
        check(digest(backup) == saved['sha256'], 'Backup không khớp')
        if digest(before) == saved['installed']:
            after = backup if saved['existed'] else None
        else:
            start, value, end = fields['update']
            if saved['old'] is not None:
                text = text[:value] + json.dumps(saved['old']) + text[end:]
            else:
                # Drop only the property and one comma, preserving adjacent comments.
                comma = re.match(r'\s*,', clean[end:])
                if comma:
                    at = end + comma.end() - 1
                    text = text[:at] + text[at + 1:]
                elif len(data) > 1:
                    at = clean.rindex(',', 0, start)
                    text = text[:at] + ' ' + text[at + 1:]
                text = text[:start] + text[end:]
            after = text.encode()
        expected = {k: v for k, v in data.items() if k != 'update'}
        if saved['old'] is not None:
            expected['update'] = saved['old']
    else:
        check(not Path('/etc/opencode').exists() and not any(k.startswith('OPENCODE_CONFIG') for k in os.environ),
              'Có chính sách hoặc cấu hình khác; không đổi update')
        if 'update' in fields:
            _, value, end = fields['update']
            text = text[:value] + '"auto"' + text[end:]
        else:
            at = clean.index('{') + 1
            text = text[:at] + '\n  "update": "auto"' + (',' if fields else '\n') + text[at:]
        after, expected = text.encode(), dict(data, update='auto')
    check(parse(after.decode() if after else '{}', path == paths[1])[0] == expected, 'Xác thực cấu hình thất bại')
    if not remove:
        backup = 'before-' + digest(before or b'') + '.bak'
        if read(STATE / backup) is None:
            replace(STATE / backup, None, before or b'')
        check(read(STATE / backup) == (before or b''), 'Sai backup')
        record['update'] = dict(path=str(path), old=current, existed=before is not None, backup=backup,
                                sha256=digest(before or b''), installed=digest(after))
        persist(record)
    replace(path, before, after)
    if remove:
        del record['update']
        persist(record)
    print('REMOVED' if remove else 'CONFIG_ONLY', 'update')


def digest(data):
    return hashlib.sha256(data).hexdigest() if data is not None else None


def persist(record):
    replace(RECORD, read(RECORD), json.dumps(record, sort_keys=True).encode())


def active_binary():
    """Open the same verified inode we will execute. Do not call the old installer via PATH."""
    try:
        pointer = VERSIONS / 'current'
        version = os.readlink(pointer)
        check(pointer.lstat().st_uid == os.geteuid() and re.fullmatch(r'\d+\.\d+\.\d+(?:-[A-Za-z0-9.]+)?', version, re.ASCII),
              'current không trỏ vào một bản NTL đã stage')
        folder = VERSIONS / version
        check(folder.resolve(strict=True) == folder, 'Đường dẫn bản đã stage có symlink')
        for parent in (VERSIONS, folder):
            info = parent.stat()
            check(stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid() and not info.st_mode & 0o022,
                  'Thư mục bản đã stage không an toàn')
        receipt_fd = os.open(folder / 'STAGED.json', os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        with os.fdopen(receipt_fd, 'rb') as receipt:
            info = os.fstat(receipt.fileno())
            check(stat.S_ISREG(info.st_mode) and info.st_uid == os.geteuid() and info.st_nlink == 1 and
                  not info.st_mode & 0o7022, 'Biên nhận stage không an toàn')
            raw = receipt.read(2**20 + 1)
        check(len(raw) <= 2**20, 'Biên nhận stage quá lớn')
        record = json.loads(raw)
        check(isinstance(record, dict) and re.fullmatch(r'[0-9a-f]{64}', str(record.get('package_sha256', ''))),
              'Thiếu biên nhận stage')
        fd = os.open(folder / 'ntl', os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            info = os.fstat(fd)
            check(stat.S_ISREG(info.st_mode) and info.st_uid == os.geteuid() and info.st_nlink == 1 and
                  info.st_mode & 0o500 == 0o500 and not info.st_mode & 0o7022,
                  'Binary đang kích hoạt không an toàn')
            with os.fdopen(os.dup(fd), 'rb') as stream:
                check(stream.read(4) == b'\x7fELF', 'Binary đã stage không phải ELF')
                sha = hashlib.sha256(b'\x7fELF')
                for chunk in iter(lambda: stream.read(64 * 1024), b''):
                    sha.update(chunk)
                check(sha.hexdigest() == record.get('binary_sha256'), 'Binary đã đổi sau khi stage')
            after = os.fstat(fd)
            check((after.st_ctime_ns, after.st_nlink) == (info.st_ctime_ns, info.st_nlink),
                  'Binary đang kích hoạt vừa thay đổi')
            return fd
        except BaseException:
            os.close(fd)
            raise
    except (OSError, ValueError) as error:
        raise SystemExit(f'Không xác minh được bản đang kích hoạt: {error}') from error


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['install', 'remove', 'enable-opencode-update', 'restore-opencode-update'])
    parser.add_argument('--dry-run', action='store_true', help='Chỉ xem các tệp sẽ cài hoặc gỡ')
    parser.add_argument('--json', action='store_true', help='Xuất kết quả cài hoặc gỡ dạng JSON')
    args = parser.parse_args()
    if args.action in ('install', 'remove'):
        binary = active_binary()
        try:
            argv = ['ntl', *(['--json'] if args.json else []),
                    'install' if args.action == 'install' else 'uninstall', '--managed']
            if args.dry_run:
                argv.append('--dry-run')
            # Old CLIs reject --managed before touching files, even after a rollback.
            os.execve(binary, argv, os.environ)
        finally:
            os.close(binary)
    check(not args.dry_run and not args.json, '--dry-run và --json chỉ dành cho install/remove')
    os.umask(0o077)
    private_parent(RECORD)
    check(not STATE.stat().st_mode & 0o077, 'Cần thư mục backup riêng tư')
    with os.fdopen(os.open(STATE / 'lock', os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK, 0o600), 'r+') as lock:
        info = os.fstat(lock.fileno())
        check(stat.S_ISREG(info.st_mode) and info.st_uid == os.geteuid() and info.st_nlink == 1 and
              stat.S_IMODE(info.st_mode) == 0o600, 'Khóa cài đặt không an toàn')
        fcntl.flock(lock, fcntl.LOCK_EX)
        record = json.loads(read(RECORD) or b'{}')
        if args.action == 'restore-opencode-update':
            configure(record, True)
        else:
            oc = HOME / '.opencode/bin/opencode'
            check(oc.is_file() and not oc.is_symlink() and oc.stat().st_uid == os.getuid(), 'Không tự quản bản OpenCode này')
            binary = active_binary()
            try:
                result = subprocess.run([f'/proc/self/fd/{binary}', '--json', 'opencode-check'], pass_fds=(binary,),
                                        capture_output=True, timeout=90)
            finally:
                os.close(binary)
            check(result.returncode == 0 and json.loads(result.stdout)['status'] == 'READY', 'Chưa có phép kiểm tương thích đạt')
            configure(record, False)


if __name__ == '__main__':
    main()
