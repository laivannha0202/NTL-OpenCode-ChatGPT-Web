#!/usr/bin/env bash
# Publish an already built/tested package to a local stable feed. No network or Git writes.
set -euo pipefail
if (( $# < 4 || $# > 5 )); then
  echo 'Cách dùng: bash scripts/ntl-release-feed.sh THƯ_MỤC_FEED GÓI.tar.gz BINARY_NTL_ĐÃ_KIỂM KHÓA_KÝ [SỐ_NGÀY_1_ĐẾN_30]' >&2
  exit 2
fi
feed=$(realpath -- "$1")
package=$(realpath -- "$2")
binary=$(realpath -- "$3")
key=$(realpath -- "$4")
days=${5:-14}
[[ -d $feed && -f $package && -x $binary && -f $key ]]
for path in "$feed" "$key"; do
  while [[ $path != / ]]; do
    if [[ -e $path/.git ]]; then echo 'Nguồn phát hành và khóa ký phải nằm ngoài checkout' >&2; exit 2; fi
    path=$(dirname -- "$path")
  done
done
[[ $key != "$feed"/* ]] || { echo 'Không để khóa ký trong thư mục phát hành' >&2; exit 2; }
umask 077
exec 9>"$feed/.publish.lock"
flock -x 9
work=$(mktemp -d "$feed/.publish.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/home"
cp -- "$package" "$work/package"
/usr/bin/python3 -I - "$work" "$binary" "$days" <<'PY'
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import time

work, binary = map(Path, sys.argv[1:3])
days = int(sys.argv[3])
assert 1 <= days <= 30, 'expiry must be 1–30 days'
package = work / 'package'
size = package.stat().st_size
assert 0 < size <= 256 << 20, 'invalid compressed size'
with package.open('rb') as stream:
    digest = hashlib.file_digest(stream, 'sha256').hexdigest()
with tarfile.open(package, 'r:gz') as archive:
    members = {}
    total = 0
    for member in archive:
        name = member.name
        assert len(members) < 10_000 and '\\' not in name and not {'', '.', '..'}.intersection(name.split('/')), 'unsafe path'
        assert name not in members and (member.isdir() or member.isfile()) and not member.mode & 0o7000, 'unsafe member'
        total += member.size
        assert total <= 1 << 30, 'expanded release too large'
        members[name] = member
    (root,) = {name.split('/')[0] for name in members}
    def member(name):
        return archive.extractfile(members[f'{root}/{name}'])
    with member('BUILD.json') as stream:
        build = json.load(stream)
    assert build['name'] == 'ntl' and re.fullmatch(r'(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}', build['version']), 'not a stable NTL build'
    assert build['target'] == 'x86_64-unknown-linux-gnu' and re.fullmatch(r'GLIBC_[0-9]+\.[0-9.]+', build['requires_glibc']), 'bad platform'
    with member('ntl') as packed, binary.open('rb') as candidate:
        assert hashlib.file_digest(packed, 'sha256').digest() == hashlib.file_digest(candidate, 'sha256').digest(), 'tested binary differs from archive'
    with member('schema/response.v1.schema.json') as stream:
        schema = hashlib.file_digest(stream, 'sha256').hexdigest()

env = {'HOME': str(work / 'home'), 'PATH': '/usr/local/bin:/usr/bin:/bin'}
assert subprocess.check_output([binary, '--version'], env=env, cwd=work, timeout=10).decode().strip() == f"ntl {build['version']}"
contract = json.loads(subprocess.check_output([binary, '--json', 'update', 'contract'], env=env, cwd=work, timeout=10))
assert contract['schema_sha256'] == schema, 'archived schema differs from embedded schema'
at = int(time.time())
artifact = f"ntl-{build['version']}-{digest}.tar.gz"
manifest = dict(format=1, channel='stable', issued_at=at, expires_at=at + days*86400,
                version=build['version'], target=build['target'], requires_glibc=build['requires_glibc'],
                artifact=artifact, size=size, sha256=digest, contract=contract)
(work / 'stable.json').write_text(json.dumps(manifest, indent=2) + '\n', encoding='utf-8')
(work / 'artifact-name').write_text(artifact, encoding='utf-8')
PY
ssh-keygen -Y sign -n ntl-release -f "$key" "$work/stable.json"
artifact=$(<"$work/artifact-name")
# Publish the artifact first; during the two atomic manifest file replacements, readers reject a transient mismatched signature.
chmod 644 "$work/package" "$work/stable.json" "$work/stable.json.sig"
mv -fT -- "$work/package" "$feed/$artifact"
mv -fT -- "$work/stable.json.sig" "$feed/stable.json.sig"
mv -fT -- "$work/stable.json" "$feed/stable.json"
printf '%s\n' "$feed/$artifact"
