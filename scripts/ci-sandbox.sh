#!/usr/bin/env bash
# Chỉ dành cho runner GitHub dùng một lần. Cài bubblewrap, rồi dừng job nếu sandbox không chạy: không có đường né.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "chỉ chạy trong GitHub Actions" >&2; exit 1; }
sudo apt-get update -qq
sudo apt-get install -y -qq bubblewrap
# Ubuntu 24.04 chặn user namespace không đặc quyền bằng AppArmor.
sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0
bwrap --unshare-all --ro-bind / / --proc /proc --dev /dev -- /bin/sh -c 'test "$(grep -c : /proc/net/dev)" = 1'
echo "sandbox hoạt động"
