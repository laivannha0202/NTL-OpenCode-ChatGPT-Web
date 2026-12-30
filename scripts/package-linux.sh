#!/usr/bin/env bash
# Đóng gói bản Linux x86_64 từ commit sạch vào dist/. Không tạo tag, không xuất bản.
set -euo pipefail
cd "$(dirname "$0")/.."
[ "$(uname -sm)" = "Linux x86_64" ] || { echo "chỉ hỗ trợ Linux x86_64" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "cây làm việc chưa sạch, hãy commit trước" >&2; exit 1; }
sha=$(git rev-parse HEAD)
version=$(cargo metadata --no-deps --format-version 1 --locked | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')
export SOURCE_DATE_EPOCH; SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)
# Không để đường dẫn cá nhân trong thông báo panic.
export RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/ntl --remap-path-prefix=$(rustc --print sysroot)=/rust"
target=target/package
cargo build --release --locked --target-dir "$target"
bin=$target/release/ntl
if strings -a "$bin" | grep -F "$HOME/" >/dev/null; then echo "binary chứa đường dẫn cá nhân" >&2; exit 1; fi
glibc=$(objdump -T "$bin" | grep -oE 'GLIBC_[0-9.]+' | sort -uV | tail -1)

name="ntl-$version-linux-x86_64"
rm -rf dist
stage=$(mktemp -d); trap 'rm -rf "$stage"' EXIT
root="$stage/$name"
mkdir -p "$root/docs" "$root/scripts" "$root/fixtures"
install -m 755 "$bin" "$root/ntl"
install -m 755 scripts/demo.sh scripts/fixture.sh "$root/scripts/"
cp -r fixtures/sum "$root/fixtures/"
cp README.md README.vi.md CHANGELOG.md LICENSE THIRD_PARTY_NOTICES.md "$root/"
cp docs/tunnel.vi.md docs/security.md docs/v3-transport.md "$root/docs/"
cp -r schema examples "$root/"
find "$root" -name __pycache__ -prune -exec rm -rf {} +
python3 scripts/crate_licenses.py > "$root/THIRD_PARTY_LICENSES.txt"
python3 - "$root/BUILD.json" "$version" "$sha" "$glibc" "$(rustc --version)" <<'PY'
import json, os, sys
path, version, sha, glibc, rustc = sys.argv[1:]
json.dump({"name": "ntl", "version": version, "commit": sha, "commit_time": int(os.environ["SOURCE_DATE_EPOCH"]), "rustc": rustc,
           "target": "x86_64-unknown-linux-gnu", "linking": "dynamic", "requires_glibc": glibc, "runtime_needs": ["git", "bubblewrap"],
           "optional": ["xclip", "OpenCode 2.x", "tunnel-client"], "plugin": "nhúng trong binary, cài bằng ntl install hoặc ntl open"},
          open(path, "w"), ensure_ascii=False, indent=2)
PY
(cd "$root" && find . -type f ! -name MANIFEST.txt -printf '%P\n' | LC_ALL=C sort > MANIFEST.txt)
mkdir dist
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" -C "$stage" -czf "dist/$name.tar.gz" "$name"
cp "$root/BUILD.json" dist/
cp docs/release-notes.md dist/RELEASE_NOTES.md
(cd dist && sha256sum "$name.tar.gz" BUILD.json RELEASE_NOTES.md > SHA256SUMS)
echo "dist/$name.tar.gz từ $sha, cần $glibc"
