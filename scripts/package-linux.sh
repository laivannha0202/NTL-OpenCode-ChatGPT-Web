#!/usr/bin/env bash
# Đóng gói bản Linux x86_64 từ commit sạch vào dist/. Không tạo tag, không xuất bản.
set -euo pipefail
cd "$(dirname "$0")/.."
[ "$(uname -sm)" = "Linux x86_64" ] || { echo "chỉ hỗ trợ Linux x86_64" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "cây làm việc chưa sạch, hãy commit trước" >&2; exit 1; }
sha=$(git rev-parse HEAD)
version=$(cargo metadata --no-deps --format-version 1 --locked | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')
export SOURCE_DATE_EPOCH; SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)
scripts/build-release.sh
bin=target/release/ntl
if strings -a "$bin" | grep -F "$HOME/" >/dev/null; then echo "binary chứa đường dẫn cá nhân" >&2; exit 1; fi
glibc=$(objdump -T "$bin" | grep -oE 'GLIBC_[0-9.]+' | sort -uV | tail -1)

name="ntl-$version-linux-x86_64"
rm -rf dist
stage=$(mktemp -d); trap 'rm -rf "$stage"' EXIT
root="$stage/$name"
mkdir -p "$root/scripts" "$root/fixtures"
install -m 755 "$bin" "$root/ntl"
install -m 755 scripts/demo.sh scripts/fixture.sh scripts/nhap-khoa.sh "$root/scripts/"
install -m 755 scripts/ntl-update-timer.sh scripts/ntl-release-feed.sh scripts/user-install.py "$root/scripts/"
install -m 755 scripts/install-bundle.py scripts/report_v622.py scripts/pdf_fixtures.py "$root/scripts/"
mkdir -p "$root/tests/fixtures/pdf-v621" "$root/ban-giao-v6-2-1"
install -m 644 tests/fixtures/pdf-v621/locked.pdf "$root/tests/fixtures/pdf-v621/"
install -m 644 ban-giao-v6-2-1/pdf-plan.json "$root/ban-giao-v6-2-1/"
# Mọi công cụ thử thật, trừ bài tự kiểm của chúng (cần mã nguồn). Skills đã nhúng trong binary.
for tool in scripts/live*.py; do
  case $tool in scripts/live*_test.py) ;; *) install -m 755 "$tool" "$root/scripts/" ;; esac
done
install -m 755 scripts/candidate.py scripts/soak.py scripts/device_watch.py scripts/pdf_grade.py "$root/scripts/"
install -m 644 scripts/terminal.py scripts/gui_terminal.py scripts/page.py scripts/cases.py "$root/scripts/"
cp -r fixtures/sum "$root/fixtures/"
cp ./*.md LICENSE "$root/"
cp -r docs schema examples "$root/"
find "$root" -name __pycache__ -prune -exec rm -rf {} +
python3 scripts/crate_licenses.py > "$root/THIRD_PARTY_LICENSES.txt"
python3 - "$root/BUILD.json" "$version" "$sha" "$glibc" "$(rustc --version)" <<'PY'
import json, os, sys
path, version, sha, glibc, rustc = sys.argv[1:]
json.dump({"name": "ntl", "version": version, "commit": sha, "commit_time": int(os.environ["SOURCE_DATE_EPOCH"]), "rustc": rustc,
           "target": "x86_64-unknown-linux-gnu", "linking": "dynamic", "requires_glibc": glibc, "runtime_needs": ["git", "bubblewrap", "python3 >= 3.11", "tar"],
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
