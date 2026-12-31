#!/usr/bin/env python3
"""NTL không dùng GitHub Actions. Báo lỗi nếu định nghĩa workflow quay lại. Không cần mạng.

  check_no_actions.py [THƯ_MỤC] [--package GÓI.tar.gz]     xem cây làm việc, index và HEAD của THƯ_MỤC, rồi danh sách tệp trong gói
  check_no_actions.py --self-test                           chứng minh nó bắt được workflow giả đặt ở từng nơi

Chỉ xét nơi GitHub đọc định nghĩa: .github/workflows/, .github/actions/ và action.yml ở gốc. Chữ "action" trong mã không bị xét, và báo cáo
của các bản trước vẫn được nhắc tới Actions.
"""
import argparse, io, pathlib, re, subprocess, tarfile, tempfile
from cases import ok

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFINITION = re.compile(r"(^|/)\.github/(workflows|actions)/|^action\.ya?ml$")


def git(root, *args):
    out = subprocess.run(["git", "-C", root, *args], capture_output=True, text=True)
    if out.returncode:
        raise SystemExit(f"BLOCKED không đọc được Git của {root}: {out.stderr.strip()}")
    return [f for f in out.stdout.split("\0") if f]


def found(root, package=None):
    root = pathlib.Path(root)
    places = {"cây làm việc": [str(p.relative_to(root)) for top in (root / ".github", *root.glob("action.y*ml")) for p in ([top] if top.is_file() else top.rglob("*")) if p.is_file()],
              "index": git(root, "ls-files", "-z"), "HEAD": git(root, "ls-tree", "-r", "-z", "--name-only", "HEAD")}
    if package:
        with tarfile.open(package) as tar:
            # Mọi thứ trong gói nằm dưới một thư mục.
            places["gói"] = [name.partition("/")[2] for name in tar.getnames()]
    return [f"{where}: {name}" for where, names in places.items() for name in names if DEFINITION.search(name)]


def self_test():
    with tempfile.TemporaryDirectory() as tmp:
        repo, name = pathlib.Path(tmp) / "repo", ".github/workflows/gia.yml"
        run = lambda *a: subprocess.run(["git", "-C", repo, "-c", "user.name=n", "-c", "user.email=n@localhost", "-c", "core.hooksPath=/dev/null", *a], check=True, capture_output=True)
        (repo / ".github").mkdir(parents=True)
        (repo / ".github/CODEOWNERS").write_text("* @x\n")
        (repo / "action.rs").write_text("// action, workflow\n")
        run("init", "-q")
        run("add", "-A")
        run("commit", "-qm", "sạch")
        seen = {"bản sạch": found(repo) == []}
        (repo / name).parent.mkdir()
        (repo / name).write_text("on: push\n")
        seen["cây làm việc"] = found(repo) == [f"cây làm việc: {name}"]
        run("add", "-A")
        (repo / name).unlink()
        seen["index"] = found(repo) == [f"index: {name}"]
        run("commit", "-qm", "giả")
        run("rm", "-q", "--cached", name)
        seen["HEAD"] = found(repo) == [f"HEAD: {name}"]
        run("commit", "-qm", "bỏ")
        (repo / "action.yml").write_text("runs: {}\n")
        seen["action.yml ở gốc"] = found(repo) == ["cây làm việc: action.yml"]
        (repo / "action.yml").unlink()
        package = pathlib.Path(tmp) / "goi.tar.gz"
        with tarfile.open(package, "w:gz") as tar:
            tar.addfile(tarfile.TarInfo(f"ntl-0/{name}"), io.BytesIO())
        seen["gói"] = found(repo, package) == [f"gói: {name}"]
    for name, good in seen.items():
        ok(good, f"kiểm tra không có Actions: {name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("root", nargs="?", default=ROOT)
    parser.add_argument("--package")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
    bad = found(args.root, args.package)
    ok(not bad, "không có workflow hay action nào trong cây, index, HEAD" + (" và gói" if args.package else ""), bad)


if __name__ == "__main__":
    main()
