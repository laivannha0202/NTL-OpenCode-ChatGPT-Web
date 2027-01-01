#!/usr/bin/env python3
"""Nghiệm thu thật V6 với ChatGPT Free của bạn, chỉ trên repo mồi do script này tạo. Lái OpenCode thật qua ntl go, không đọc trang ChatGPT.

  live_v6.py --ntl NTL --mode auto|think code     L4: một yêu cầu, sửa nhiều tệp, test đỏ rồi xanh, bài thử độc lập
  live_v6.py --ntl NTL --mode auto|think ask      L2, L3: một câu ngắn rồi một câu hỏi tiếp
  live_v6.py --ntl NTL --mode auto|think image    L10: hai ảnh sinh ngẫu nhiên và một PDF, đáp án không nằm trong repo hay yêu cầu
  live_v6.py --ntl NTL --mode auto|think pdf      L10: PDF một trang chỉ có hình, không trích được chữ nào
  live_v6.py --ntl NTL --mode auto two            L6, L11: hai phiên cùng repo sửa cùng tệp, rồi hủy một phiên trong khi phiên kia chạy
  live_v6.py --ntl NTL --mode auto|think models  L5: mở cả hai chế độ, chọn trong /models. Chế độ kia chưa ghép thì không được rơi vào đoạn chat này
  live_v6.py --ntl NTL --mode auto|think ui      L10: gửi ảnh chụp một trang vỡ bố cục ở 390 và 1366 px, sửa, rồi đo lại bằng trình duyệt sạch
  live_v6.py --ntl NTL --mode auto|think rust    L12: sửa một lỗi cài sẵn trong bản sao mã ntl do ntl improve workspace tạo ở live6/ban-sao-ntl
  live_v6.py --ntl NTL --mode auto|think read    L1: ping với nonce, rồi đọc một tệp có nội dung ngẫu nhiên vừa commit trong repo riêng
  live_v6.py --ntl NTL status                     các ca đã có kết quả với đúng binary này

Mỗi yêu cầu tốn một tin nhắn Free. Không ca nào tự gửi lại. Ca đã PASS với cùng binary thì được bỏ qua, thêm --again để chạy lại.
Kết quả: ~/.local/state/ntl/live6/results.json, không có câu trả lời, mã ghép hay liên kết đoạn chat.
"""
import argparse, base64, concurrent.futures, hashlib, json, os, pathlib, random, re, secrets, shutil, subprocess, sys, tempfile, time
from page import Tab, launch
from terminal import Terminal

STATE = pathlib.Path(os.environ.get("XDG_STATE_HOME") or pathlib.Path.home() / ".local/state") / "ntl/live6"
WAIT_S = 1500
WORDS = ("ĐANG NỐI LẠI", "CHỜ THẺ", "Phiên này chưa ghép", "CẦN GHÉP LẠI", "USER_ACTION_REQUIRED", "DELIVERY_UNKNOWN", "KẾ HOẠCH", "SKILL:", "ĐANG SỬA", "ĐÃ TEST", "XẾP HÀNG", "CHƯA MỞ ĐƯỢC")

# Lỗi nằm ở ba tệp. Bài thử có sẵn chỉ thấy triệu chứng ở báo cáo.
SHOP = {
    "README.md": "# Kho\n\nTính tiền đơn hàng. Tiền là số nguyên đồng. Giảm giá theo phần trăm, làm tròn xuống tới đồng, tính một lần trên tổng.\n",
    "kho/__init__.py": "",
    "kho/gia.py": '"""Giá và giảm giá."""\n\n\ndef thanh_tien(don_gia, so_luong):\n    """Tiền của một dòng hàng."""\n    if so_luong < 0:\n        raise ValueError("số lượng âm")\n    return don_gia * so_luong\n\n\ndef giam(tong, phan_tram):\n    """Số tiền được giảm, làm tròn xuống tới đồng. phan_tram từ 0 đến 100, kể cả hai đầu."""\n    if not 0 < phan_tram < 100:\n        raise ValueError("phần trăm sai")\n    return round(tong * phan_tram / 100)\n',
    "kho/don.py": '"""Đơn hàng."""\nfrom kho.gia import giam, thanh_tien\n\n\nclass Don:\n    def __init__(self, giam_gia=0):\n        self.dong = []\n        self.giam_gia = giam_gia\n\n    def them(self, ten, don_gia, so_luong=1):\n        """Cùng tên và cùng đơn giá thì cộng dồn số lượng."""\n        for dong in self.dong:\n            if dong["ten"] == ten:\n                dong["so_luong"] = so_luong\n                return\n        self.dong.append({"ten": ten, "don_gia": don_gia, "so_luong": so_luong})\n\n    def tong(self):\n        return sum(thanh_tien(d["don_gia"], d["so_luong"]) for d in self.dong)\n\n    def phai_tra(self):\n        tong = self.tong()\n        return tong - giam(tong, self.giam_gia)\n',
    "kho/bao_cao.py": '"""Báo cáo nhiều đơn."""\nfrom kho.gia import giam\n\n\ndef doanh_thu(cac_don):\n    """Tổng tiền khách phải trả của mọi đơn."""\n    return sum(d.phai_tra() - giam(d.phai_tra(), d.giam_gia) for d in cac_don)\n\n\ndef ban_chay(cac_don):\n    """Tên hàng bán nhiều nhất theo số lượng. Bằng nhau thì theo thứ tự chữ cái. Không có đơn nào thì None."""\n    dem = {}\n    for don in cac_don:\n        for dong in don.dong:\n            dem[dong["ten"]] = dem.get(dong["ten"], 0) + dong["so_luong"]\n    return max(dem, key=lambda ten: dem[ten])\n',
    "tests/__init__.py": "",
    "tests/test_kho.py": 'import unittest\n\nfrom kho.bao_cao import ban_chay, doanh_thu\nfrom kho.don import Don\n\n\ndef don(*dong, giam_gia=0):\n    d = Don(giam_gia)\n    for x in dong:\n        d.them(*x)\n    return d\n\n\nclass Kho(unittest.TestCase):\n    def test_doanh_thu(self):\n        self.assertEqual(doanh_thu([don(("bút", 3000, 2)), don(("vở", 10999, 1), giam_gia=10)]), 6000 + 9900)\n\n    def test_cong_don(self):\n        self.assertEqual(don(("bút", 3000, 2), ("bút", 3000, 3)).tong(), 15000)\n\n    def test_ban_chay(self):\n        self.assertEqual(ban_chay([don(("vở", 1, 2), ("bút", 1, 2))]), "bút")\n        self.assertIsNone(ban_chay([]))\n\n\nif __name__ == "__main__":\n    unittest.main()\n',
}
SHOP_CHECK = '''from kho.gia import giam
from kho.don import Don
from kho.bao_cao import ban_chay, doanh_thu
assert (giam(999, 0), giam(999, 100), giam(10999, 10), giam(1, 99)) == (0, 999, 1099, 0)
for sai in (-1, 101):
    try: giam(1, sai)
    except ValueError: pass
    else: raise SystemExit("nhận phần trăm sai")
d = Don(100); d.them("a", 5, 2); d.them("a", 7, 1); d.them("a", 5)
assert len(d.dong) == 2 and d.tong() == 22 and d.phai_tra() == 0, d.dong
assert doanh_thu([d]) == 0 and doanh_thu([]) == 0 and ban_chay([d]) == "a"
assert giam(10**18 + 9, 10) == (10**18 + 9) // 10
'''
SHOP_ASK = "Test của repo này đang đỏ. Đọc README và mã, tìm mọi nguyên nhân, sửa phần triển khai cho đúng tài liệu và docstring, không sửa test. Chạy lại test tới khi xanh rồi báo nguyên nhân, tệp đã đổi và kết quả."

# Biên nửa mở, qua nửa đêm, khoảng chạm nhau: bản sửa đầu dễ sót một trường hợp.
TIME = {
    "README.md": "# Lịch\n\nKhoảng thời gian trong ngày, nửa mở `[bắt đầu, kết thúc)`, viết `HH:MM-HH:MM`. `24:00` là cuối ngày. Kết thúc nhỏ hơn bắt đầu nghĩa là qua nửa đêm, và được tách làm hai khoảng trong cùng một ngày. Hai đầu bằng nhau là lỗi.\n",
    "lich/__init__.py": "",
    "lich/doc.py": '"""Đọc khoảng thời gian."""\n\n\ndef phut(chu):\n    """\'HH:MM\' thành số phút từ 0 đến 1440. Sai dạng hoặc sai giờ thì ValueError."""\n    gio, p = chu.split(":")\n    return int(gio) * 60 + int(p)\n\n\ndef khoang(chu):\n    """Danh sách các khoảng (bắt đầu, kết thúc) trong ngày."""\n    a, b = map(phut, chu.split("-"))\n    if a > b:\n        raise ValueError("kết thúc trước bắt đầu")\n    return [(a, b)]\n',
    "lich/gop.py": '"""Gộp khoảng và tìm chỗ trống."""\nfrom lich.doc import khoang\n\n\ndef gop(cac_khoang):\n    """Gộp các khoảng chồng hoặc chạm nhau, theo thứ tự thời gian. Không đổi danh sách đầu vào."""\n    cac_khoang.sort()\n    ra = [cac_khoang[0]]\n    for a, b in cac_khoang[1:]:\n        if a < ra[-1][1]:\n            ra[-1] = (ra[-1][0], b)\n        else:\n            ra.append((a, b))\n    return ra\n\n\ndef trong(ban, dai):\n    """Các khoảng trống trong ngày dài ít nhất `dai` phút, khi biết các chuỗi khoảng bận."""\n    ra, truoc = [], 0\n    for a, b in gop([k for chu in ban for k in khoang(chu)]):\n        if a - truoc > dai:\n            ra.append((truoc, a))\n        truoc = b\n    return ra\n',
    "tests/__init__.py": "",
    "tests/test_lich.py": 'import unittest\n\nfrom lich.doc import khoang, phut\nfrom lich.gop import gop, trong\n\n\nclass Lich(unittest.TestCase):\n    def test_phut(self):\n        self.assertEqual((phut("00:00"), phut("09:30"), phut("24:00")), (0, 570, 1440))\n        for sai in ("24:01", "9:75", "xx:10", "-1:00", "10"):\n            with self.assertRaises(ValueError, msg=sai):\n                phut(sai)\n\n    def test_qua_dem(self):\n        self.assertEqual(khoang("22:00-02:00"), [(0, 120), (1320, 1440)])\n        with self.assertRaises(ValueError):\n            khoang("08:00-08:00")\n\n    def test_gop(self):\n        self.assertEqual(gop([(5, 9), (0, 5), (1, 2)]), [(0, 9)])\n        self.assertEqual(gop([]), [])\n\n    def test_trong(self):\n        self.assertEqual(trong(["08:00-12:00", "13:00-17:00"], 60), [(0, 480), (720, 780), (1020, 1440)])\n\n\nif __name__ == "__main__":\n    unittest.main()\n',
}
TIME_CHECK = '''from lich.doc import khoang, phut
from lich.gop import gop, trong
vao = [(3, 4), (1, 9), (2, 3)]
assert gop(vao) == [(1, 9)] and vao == [(3, 4), (1, 9), (2, 3)], "đổi đầu vào hoặc gộp sai khoảng nằm trong"
assert khoang("22:00-00:00") in ([(1320, 1440)],), khoang("22:00-00:00")
assert khoang("00:00-24:00") == [(0, 1440)] and trong(["00:00-24:00"], 1) == []
assert trong([], 1440) == [(0, 1440)] and trong(["22:00-02:00"], 1) == [(120, 1320)]
for sai in ("", "10:00", "10:00-", "10:00-11:00-12:00", "25:00-26:00", "10:5x-11:00"):
    try: khoang(sai)
    except ValueError: pass
    else: raise SystemExit("nhận " + repr(sai))
'''
TIME_ASK = "Test của repo này đang đỏ. Làm cho mã đúng với README và docstring, kể cả các trường hợp biên mà test chưa nêu. Không sửa test. Mỗi lần sửa phải chạy lại test, còn đỏ thì đọc output và sửa tiếp. Cuối cùng báo từng nguyên nhân, tệp đã đổi và kết quả test."
PAGE = {
    "README.md": "# Trang\n\nMột trang tĩnh, không script. Phải dùng được ở bề rộng 390 px lẫn 1366 px.\n",
    "trang/index.html": '<!doctype html>\n<html lang="vi">\n<meta charset="utf-8">\n<title>Cửa hàng</title>\n<link rel="stylesheet" href="style.css">\n<header><h1>Cửa hàng</h1><nav><a href="#a">Sản phẩm</a><a href="#b">Giỏ hàng</a><a href="#c">Liên hệ</a></nav></header>\n<main>\n<section class="the"><h2>Bút</h2><p>Bút bi xanh, viết trơn, hộp mười hai cây.</p><button>Mua</button></section>\n<section class="the"><h2>Vở</h2><p>Vở kẻ ngang hai trăm trang, giấy không lem.</p><button>Mua</button></section>\n<section class="the"><h2>Thước</h2><p>Thước nhựa ba mươi phân, vạch rõ.</p><button>Mua</button></section>\n</main>\n</html>\n',
    "trang/style.css": "body { margin: 0; font: 16px/1.5 sans-serif; color: #222 }\nheader { display: flex; width: 1200px; padding: 16px; background: #123; color: #234 }\nnav { margin-left: 600px }\nnav a { color: #9cf; margin-right: 4px; font-size: 12px }\nmain { display: flex; width: 1200px }\n.the { width: 380px; margin: 10px; padding: 16px; border: 1px solid #ccc }\nbutton { height: 18px; font-size: 10px }\n",
    "tests/__init__.py": "",
    "tests/test_trang.py": 'import pathlib\nimport re\nimport unittest\n\nCSS = pathlib.Path("trang/style.css").read_text()\nHTML = pathlib.Path("trang/index.html").read_text()\n\n\nclass Trang(unittest.TestCase):\n    def test_viewport(self):\n        self.assertIn("width=device-width", HTML)\n\n    def test_khong_be_rong_co_dinh_lon(self):\n        self.assertFalse([w for w in re.findall(r"(?<!-)width:\\s*(\\d+)px", CSS) if int(w) > 360])\n\n    def test_khong_script(self):\n        self.assertNotIn("<script", HTML)\n',
}
PAGE_ASK = "Hai ảnh gửi kèm là trang trong thư mục trang/, chụp ở bề rộng 390 px rồi 1366 px. Nhìn ảnh, nêu từng lỗi bố cục rồi sửa HTML và CSS: không cuộn ngang ở 360, 390, 768, 1280 và 1366 px; giữ menu dùng được bằng bàn phím, chữ đủ tương phản, nút và liên kết cao ít nhất 44 px, ba thẻ cùng hàng trên desktop. Không đổi nội dung chữ, không thêm script, không sửa test. Chạy lại test."
RUST_ASK = "Đây là bản sao an toàn của ntl. Test unit đang đỏ. Đọc output test, tìm nguyên nhân gốc trong mã Rust và sửa tối thiểu. Không sửa test nào, kể cả test nằm trong tệp nguồn. Chạy lại unit và fmt rồi báo nguyên nhân."
# Test có sẵn không bắt được ca này. Nó được giữ riêng để chấm bản vá, và chỉ nói cho ChatGPT khi bản vá trượt.
RUST_CASE = '''
    #[test]
    fn doc_lap() {
        for (old, diff, want) in [
            ("a\\nb\\n", "@@ -2 +2 @@\\n-b\\n+B\\n\\\\ No newline at end of file\\n", "a\\nB"),
            ("a\\nb", "@@ -2 +2 @@\\n-b\\n\\\\ No newline at end of file\\n+B\\n", "a\\nB\\n"),
            ("a\\nb", "@@ -2 +2 @@\\n-b\\n\\\\ No newline at end of file\\n+B\\n\\\\ No newline at end of file\\n", "a\\nB"),
            ("a\\nb", "@@ -1 +1 @@\\n-a\\n+A\\n", "A\\nb"),
        ] {
            assert_eq!(run(old, diff).unwrap(), want);
        }
    }
}
'''
RUST_REVIEW = "Bản vá của bạn còn sai một ca mà test chưa có. Tệp cũ kết thúc bằng xuống dòng, và bản vá bỏ xuống dòng đó, nghĩa là dấu '\\ No newline at end of file' chỉ đứng sau dòng thêm. Khi đó kết quả phải không còn xuống dòng cuối, nhưng mã của bạn vẫn giữ. Sửa tối thiểu cho đúng cả ca này lẫn các ca đang đạt. Không sửa test. Chạy lại unit và fmt."
CODE = {"auto": ("kho", SHOP, SHOP_CHECK, SHOP_ASK), "think": ("lich", TIME, TIME_CHECK, TIME_ASK)}


class Stop(Exception):
    pass


def flat(text):
    return re.sub(r"[\s│┃]+", "", text)


class Live:
    def __init__(self, ntl, mode, kit=None):
        self.ntl, self.mode = str(pathlib.Path(ntl).resolve()), mode
        STATE.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.sha = hashlib.sha256(pathlib.Path(self.ntl).read_bytes()).hexdigest()
        self.version = subprocess.run([self.ntl, "--version"], capture_output=True, text=True).stdout.strip()
        name, files, self.check, self.request = kit or CODE[mode]
        self.repo = STATE / (name if name == "ban-sao-ntl" else f"moi-{name}")
        if not self.repo.exists():
            for path, text in files.items():
                (self.repo / path).parent.mkdir(parents=True, exist_ok=True)
                (self.repo / path).write_text(text)
            git = ["git", "-C", self.repo, "-c", "user.name=ntl", "-c", "user.email=ntl@localhost", "-c", "core.hooksPath=/dev/null"]
            for args in (["init", "-q", "-b", "main"], ["add", "-A"], ["commit", "-qm", "base"]):
                subprocess.run([*git, *args], check=True)
            # Quyền tự áp dụng chỉ cho repo mồi này, và chỉ trong worktree riêng của task.
            self.call("init", "--write", "auto", "--auto-path", name, "--test", "unit=python3 -m unittest discover -s tests -v")

    def call(self, *args):
        out = subprocess.run([self.ntl, "--json", "--root", self.repo, *args], capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=120)
        return json.loads(out.stdout)

    def links(self):
        report = self.call("modes")
        return [l for l in report["relay"] if l["workspace_id"] == report["workspace_id"] and l["mode"] == self.mode]


class Results:
    def __init__(self, live):
        self.live, self.file = live, STATE / "results.json"
        self.all = json.loads(self.file.read_text()) if self.file.exists() else []

    def done(self, case):
        return any(r["case"] == case and r["mode"] == self.live.mode and r["binary_sha256"] == self.live.sha and r["result"] == "PASS" for r in self.all)

    def add(self, case, good, why="", **detail):
        row = {"case": case, "mode": self.live.mode, "result": "PASS" if good else "FAIL", "why": why, "evidence": "REAL_GPT_FREE", "binary_sha256": self.live.sha,
               "version": self.live.version, "at": int(time.time()), **detail}
        self.all.append(row)
        self.file.touch(mode=0o600)
        self.file.write_text(json.dumps(self.all, ensure_ascii=False, indent=1) + "\n")
        print(row["result"], case, self.live.mode, json.dumps({k: v for k, v in row.items() if k not in ("binary_sha256", "evidence")}, ensure_ascii=False), flush=True)
        return good


class Tui:
    def __init__(self, live, *args, command=None):
        self.live = live
        self.known = {l["session"] for l in live.links()}
        # Trong 15 giây, vì thẻ hỏi vài giây một lần. "open" của ntl còn tính cả thẻ vừa mất.
        self.alive = any(l["mock"] is False and (l["card_seen_at"] or 0) > time.time() - 15 for l in live.links())
        began = time.time()
        self.term = Terminal([live.ntl, *(command or ["go", live.mode]), *args], live.repo, {**os.environ, "TERM": "xterm-256color"})
        end = time.time() + 90
        while "GPT Web Free" not in self.term.screen() and time.time() < end:
            self.term.pump(0.2)
            if "What's new in" in self.term.screen():
                self.term.keys("\x1b", 0.8)
            elif "[y/N]" in self.term.screen():
                self.term.keys("y\r", 1)  # lần đầu của repo mồi, không có gì riêng tư trong đó
        if "GPT Web Free" not in self.term.screen():
            raise Stop("OpenCode không mở được: " + " ".join(self.term.screen().split())[-500:])
        self.open_s, self.session = round(time.time() - began, 1), None
        self.term.pump(2)

    def link(self):
        links = [l for l in self.live.links() if self.session in (None, l["session"])]
        fresh = max(links, key=lambda l: ((l["last_turn"] or {}).get("trail") or [[0, 0]])[0][1], default=None)
        return fresh

    def ask(self, text, wait=WAIT_S):
        """Một yêu cầu, và mọi điều máy này thấy được về nó. Không gửi lại dù hỏng."""
        before = (self.link() or {}).get("last_turn") or {}
        for char in text:
            self.term.keys(char, 0.004)
        self.term.pump(0.5)
        # Phiên mở lại còn hiện lời nhắc của các lượt trước.
        began, last, notes = time.time(), None, []
        seen = {w for w in WORDS if w in re.sub(r"[│┃]", " ", self.term.screen())}
        self.term.keys("\r", 0.5)
        while time.time() - began < wait:
            self.term.pump(1)
            screen = re.sub(r"[│┃]", " ", self.term.screen())
            for word in WORDS:
                if word in screen and word not in seen:
                    seen.add(word)
                    notes.append([word, round(time.time() - began, 1)])
                    print(f"  {notes[-1][1]:>6}s {word}", flush=True)
            link = self.link()
            turn = (link or {}).get("last_turn")
            if not turn or turn["id"] == before.get("id"):
                continue
            self.session = link["session"]
            if turn["state"] != last:
                last = turn["state"]
                print(f"  {time.time() - began:>6.1f}s {last}", flush=True)
            if last == "ANSWERED":
                self.term.pump(2)
                sends = sum(1 for state, _ in turn["trail"] if state == "SENT")
                return turn, self.term.screen(), {"answer_s": round(time.time() - began, 1), "clicks": turn["clicks"], "sends": sends, "notes": notes,
                                                  "card_alive_before": self.alive, "open_s": self.open_s, "recovery": link["recovery"], "mock": link["mock"]}
            if last == "CANCELLED":
                raise Stop("lượt bị hủy")
        raise Stop("hết giờ, không gửi lại")

    def close(self):
        self.term.close()


def independent(live, patch):
    """Bài thử mà ChatGPT không biết, trên bản sao sạch cộng đúng bản vá, trong sandbox không mạng."""
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp) / "work"
        subprocess.run(["git", "clone", "-q", live.repo, work], check=True)
        subprocess.run(["git", "-C", work, "apply", patch], check=True)
        (work / "bai_thu_rieng.py").write_text(live.check)
        box = ["bwrap", "--unshare-all", "--die-with-parent", "--clearenv", "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
               "--symlink", "usr/lib64", "/lib64", "--proc", "/proc", "--dev", "/dev", "--ro-bind", work, "/work", "--chdir", "/work", "/usr/bin/python3", "-B"]
        run = lambda *a: subprocess.run([*box, *a], timeout=60, capture_output=True, text=True)
        own, extra = run("-m", "unittest", "discover", "-s", "tests"), run("bai_thu_rieng.py")
        return own.returncode == 0, "" if extra.returncode == 0 else (extra.stderr.strip().splitlines() or ["?"])[-1][:200]


def code(live, results):
    tui = Tui(live)
    try:
        turn, screen, seen = tui.ask(live.request)
    finally:
        tui.close()
    report, status = live.call("report", "--task", turn["task_id"]), live.call("status", "--task", turn["task_id"])
    events = [json.loads(l) for l in (STATE.parent / "tasks" / turn["task_id"] / "events.jsonl").read_text().splitlines()]
    tools = [e["detail"]["tool"] for e in events if e["event"] == "call"]
    own, extra = independent(live, report["patch_file"]) if report["changed_files"] else (False, "không có bản vá")
    clean = not subprocess.run(["git", "-C", live.repo, "status", "--porcelain"], capture_output=True).stdout
    shown = all(f in flat(screen) for f in report["changed_files"])
    why = [w for ok, w in [(not seen["mock"], "client mock"), (report["status"] == "DONE", f"task {report['status']}: {report['reason']}"), (any(t["outcome"] == "failed" for t in report["before"]), "chưa có test đỏ trước khi sửa"),
                           (not any(f.startswith("tests/") for f in report["changed_files"]), "sửa test"), (own, "test có sẵn không xanh ở bản sao"), (not extra, f"bài thử độc lập: {extra}"), (clean, "cây chính bị đổi"),
                           (shown, "OpenCode không hiện đủ tệp đã đổi")] if not ok]
    outcomes = [e["detail"]["outcome"] for e in events if e["event"] == "test"]
    results.add("L4", not why, "; ".join(why), task=turn["task_id"], tools=tools, tests=outcomes, rounds=report["rounds"], retried_after_red="failed" in outcomes[1:], files=report["changed_files"], patch_in=report["patch_in"],
                plan=len(status.get("plan") or []), skill=status.get("skill"), repo=live.repo.name, **seen)


def ask(live, results):
    tui = Tui(live)
    try:
        tag, a, b = secrets.token_hex(3), secrets.randbelow(900) + 100, secrets.randbelow(900) + 100
        _, screen, seen = tui.ask(f"Không cần đọc mã. Tính {a} + {b}. Trả lời đúng một dòng: {tag}-<kết quả>", 600)
        results.add("L2", f"{tag}-{a + b}" in flat(screen), **seen)
        tui.alive = True
        _, screen, seen = tui.ask("Lấy kết quả phép tính bạn vừa trả lời, cộng thêm 7. Trả lời đúng một dòng: tiep-<kết quả>", 600)
        results.add("L3", f"tiep-{a + b + 7}" in flat(screen), **seen)
    finally:
        tui.close()


SHAPES, COLORS = ["hình tròn", "hình vuông", "hình tam giác"], {"đỏ": (214, 40, 40), "xanh lá": (40, 160, 70), "xanh dương": (40, 80, 210), "vàng": (240, 200, 20)}


def picture(path, rng):
    """Ba hình ở ba ô ngẫu nhiên của lưới 2x2, một số có hai chữ số. Tên tệp không nói gì."""
    from PIL import Image, ImageDraw, ImageFont
    image = Image.new("RGB", (640, 640), "white")
    draw, places, facts = ImageDraw.Draw(image), rng.sample([("trên trái", 0, 0), ("trên phải", 320, 0), ("dưới trái", 0, 320), ("dưới phải", 320, 320)], 3), []
    number = rng.randrange(10, 99)
    for (where, x, y), shape, color in zip(places, rng.sample(SHAPES, 3), rng.sample(list(COLORS), 3)):
        box = (x + 60, y + 60, x + 260, y + 260)
        if shape == "hình tròn":
            draw.ellipse(box, fill=COLORS[color])
        elif shape == "hình vuông":
            draw.rectangle(box, fill=COLORS[color])
        else:
            draw.polygon([(x + 160, y + 60), (x + 60, y + 260), (x + 260, y + 260)], fill=COLORS[color])
        facts.append((where, shape, color))
    left = next(p for p in [("trên trái", 0, 0), ("trên phải", 320, 0), ("dưới trái", 0, 320), ("dưới phải", 320, 320)] if p[0] not in [f[0] for f in facts])
    draw.text((left[1] + 90, left[2] + 100), str(number), fill="black", font=ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", 110))
    image.save(path)
    return facts, number


def paste(term, path):
    """Dán đường dẫn như khi thả tệp vào terminal: OpenCode nhận nó thành tệp đính kèm."""
    term.keys(f"\x1b[200~{path}\x1b[201~", 2.5)


def image(live, results, pdf=False):
    from PIL import Image
    rng, case = random.SystemRandom(), "L10-pdf" if pdf else "L10-anh"
    with tempfile.TemporaryDirectory(prefix="ntl-anh-") as tmp:
        names = [f"{secrets.token_hex(3)}.png" for _ in range(2)]
        facts = [picture(f"{tmp}/{n}", rng) for n in names]
        if pdf:
            Image.open(f"{tmp}/{names[0]}").save(f"{tmp}/{names[0]}.pdf")
            names, facts = [f"{names[0]}.pdf"], facts[:1]
        tui = Tui(live)
        try:
            for name in names:
                paste(tui.term, f"{tmp}/{name}")
            shown = tui.term.screen()
            attached = "Image" in shown or "PDF" in shown
            asked = ("Xem trang PDF gửi kèm, coi nó là ảnh 1." if pdf else "Xem hai ảnh gửi kèm theo đúng thứ tự.") + " Với từng ảnh, viết một dòng: ẢNH <1 hoặc 2>: số trong ảnh; rồi từng hình theo dạng vị trí=hình màu. Vị trí là trên trái, trên phải, dưới trái, dưới phải. Màu là đỏ, xanh lá, xanh dương, vàng. Không đọc mã."
            turn, screen, seen = tui.ask(asked, 900)
            answer = flat(screen).lower()
            missing = []
            for i, (shapes, number) in enumerate(facts):
                part = answer.rsplit(f"ảnh{i + 1}:", 1)[-1].split(f"ảnh{i + 2}:")[0] if f"ảnh{i + 1}:" in answer else ""
                if str(number) not in part:
                    missing.append(f"ảnh {i + 1}: số")
                missing += [f"ảnh {i + 1}: {where}" for where, shape, color in shapes if not re.search(flat(f"{where}=(hình )?{shape.removeprefix('hình ')} (màu )?{color}").lower(), part)]
            # Các lượt của một phiên dùng chung task, nên chỉ đếm từ lúc lượt này bắt đầu.
            events = [json.loads(l) for l in (STATE.parent / "tasks" / turn["task_id"] / "events.jsonl").read_text().splitlines()]
            tools = [e["detail"]["tool"] for e in events if e["event"] == "call" and e["at"] >= turn["trail"][0][1] // 1000]
            results.add(case, not missing, "; ".join(missing), attached_in_tui=attached, viewed=tools.count("view_attachment"), **seen)
        finally:
            tui.close()


def together(*jobs):
    """Hai terminal thật cùng lúc. Lỗi của một bên được ném lại sau khi bên kia xong."""
    with concurrent.futures.ThreadPoolExecutor() as pool:
        return [f.result() for f in [pool.submit(*job) for job in jobs]]


MEASURE = """(() => { const r = (e) => e.getBoundingClientRect(), all = (s) => [...document.querySelectorAll(s)]
const lum = (c) => { const v = c.match(/[\\d.]+/g).slice(0, 3).map((x) => { x /= 255; return x <= .03928 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4 }); return .2126 * v[0] + .7152 * v[1] + .0722 * v[2] }
const back = (e) => { for (; e; e = e.parentElement) { const c = getComputedStyle(e).backgroundColor; if (!/, 0\\)$/.test(c)) return c } return "rgb(255, 255, 255)" }
const ratio = (e) => { const [a, b] = [lum(getComputedStyle(e).color), lum(back(e))].sort((x, y) => y - x); return (a + .05) / (b + .05) }
const links = all("nav a"), anchors = links.map(e => e.getAttribute("href"))
const menu = anchors.join() === "#a,#b,#c" && links.every(e => {
  const b = r(e)
  return e.tabIndex >= 0 && b.left >= 0 && b.right <= WIDTH && e.contains(document.elementFromPoint(b.x + b.width/2, b.y + b.height/2))
})
return { menu, width: WIDTH, content: document.body.innerText.replace(/\\s+/g, ""), overflow: document.documentElement.scrollWidth - WIDTH, tap: Math.min(...all("a, button").map((e) => r(e).height)), rows: new Set(all(".the").map((e) => Math.round(r(e).top))).size, contrast: Math.min(...all("h1, h2, p, a, button").map(ratio)) } })()"""


def ui_correct(before, after):
    return (len(before) == len(after) == 5 and [row["width"] for row in after] == [390, 1366, 360, 768, 1280]
            and all(a["menu"] and a["keyboard"] and a["overflow"] <= 0 and a["tap"] >= 44 and a["contrast"] >= 4.5
                    and a["content"] == b["content"] and (a["width"] < 1280 or a["rows"] == 1)
                    for b, a in zip(before, after)))


def measure(folder, sizes, shots):
    """Đo DOM và chụp trang ở từng bề rộng, trong trình duyệt riêng với profile tạm và không mạng."""
    browser = next(filter(None, map(shutil.which, ("google-chrome-stable", "chromium", "brave-browser-stable"))))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        process, address = launch(browser, pathlib.Path(tmp, "p"), {"PATH": "/usr/bin:/bin", "HOME": tmp, "LANG": "C.UTF-8"})
        try:
            tab, found = Tab(address), []
            for width, shot in zip(sizes, shots):
                tab.send("Emulation.setDeviceMetricsOverride", width=width, height=900, deviceScaleFactor=1, mobile=width < 600)
                tab.send("Page.navigate", url=(pathlib.Path(folder) / "index.html").as_uri() + f"?width={width}")
                deadline = time.monotonic() + 5
                while not tab.js(f'location.search === "?width={width}" && document.readyState === "complete" && document.querySelector("nav") !== null'):
                    if time.monotonic() >= deadline:
                        raise RuntimeError("Không thấy menu của trang mồi")
                    time.sleep(0.05)
                row = tab.js(MEASURE.replace("WIDTH", str(width)))
                row["content"] = hashlib.sha256(row["content"].encode()).hexdigest()
                found.append(row)
                pathlib.Path(shot).write_bytes(base64.b64decode(tab.send("Page.captureScreenshot")["data"]))
                def press(key, code):
                    for kind in ("keyDown", "keyUp"):
                        tab.send("Input.dispatchKeyEvent", type=kind, key=key, code=key, windowsVirtualKeyCode=code)
                row["keyboard"] = True
                for anchor in ("#a", "#b", "#c"):
                    press("Tab", 9)
                    row["keyboard"] &= tab.js('document.activeElement.getAttribute("href")') == anchor
                press("Enter", 13)
                row["keyboard"] &= tab.js("location.hash") == "#c"
            return found
        finally:
            process.terminate()
            process.wait()


def ui(live, results):
    with tempfile.TemporaryDirectory(prefix="ntl-ui-") as tmp:
        sizes = (390, 1366, 360, 768, 1280)
        before = measure(live.repo / "trang", sizes, [f"{tmp}/truoc-{w}.png" for w in sizes])
        tui = Tui(live)
        try:
            for width in sizes[:2]:
                paste(tui.term, f"{tmp}/truoc-{width}.png")
            turn, _, seen = tui.ask(PAGE_ASK)
        finally:
            tui.close()
        report = live.call("report", "--task", turn["task_id"])
        after = []
        if report["changed_files"]:
            work = f"{tmp}/sau"
            subprocess.run(["git", "clone", "-q", live.repo, work], check=True)
            subprocess.run(["git", "-C", work, "apply", report["patch_file"]], check=True)
            keep = STATE / "ui"
            keep.mkdir(exist_ok=True)
            after = measure(f"{work}/trang", sizes, [keep / f"sau-{w}.png" for w in sizes])
            for width in sizes:
                shutil.copy(f"{tmp}/truoc-{width}.png", keep)
        good = report["status"] == "DONE" and ui_correct(before, after)
        tools = [json.loads(l)["detail"].get("tool") for l in (STATE.parent / "tasks" / turn["task_id"] / "events.jsonl").read_text().splitlines() if '"call"' in l]
        results.add("L10-ui", good, "" if good else report["reason"], before=before, after=after, files=report["changed_files"], viewed=tools.count("view_attachment"), rounds=report["rounds"], repo=live.repo.name, **seen)


def read(live, results):
    name, word = f"so-{secrets.token_hex(3)}.txt", secrets.token_hex(12)
    (live.repo / name).write_text(f"dòng một\nma: {word}\n")
    git = ["git", "-C", live.repo, "-c", "user.name=ntl", "-c", "user.email=ntl@localhost", "-c", "core.hooksPath=/dev/null"]
    for args in (["add", name], ["commit", "-qm", "tệp ngẫu nhiên"]):
        subprocess.run([*git, *args], check=True)
    tui = Tui(live, "--new")
    try:
        turn, screen, seen = tui.ask(f"Gọi ping, rồi đọc tệp {name}. Trả lời đúng một dòng: nội dung sau 'ma: '. Không sửa gì, không chạy test.")
    finally:
        tui.close()
    folder = STATE.parent / "tasks" / turn["task_id"]
    events = [json.loads(l) for l in (folder / "events.jsonl").read_text().splitlines()]
    was_read = any(e["event"] == "call" and e["detail"].get("path") == name for e in events)
    pinged = bool(json.loads((folder / "run.json").read_text()).get("ping"))
    results.add("L1", word in flat(screen) and was_read and pinged, "", pinged=pinged, was_read=was_read, repo=live.repo.name, **seen)


def graded(live, task):
    """Áp bản vá lên một bản sao sạch rồi chạy bài chấm riêng. ChatGPT không thấy bài này."""
    with tempfile.TemporaryDirectory(prefix="ntl-cham-") as tmp:
        subprocess.run(["git", "clone", "-q", live.repo, f"{tmp}/ma"], check=True)
        subprocess.run(["git", "-C", f"{tmp}/ma", "apply", live.call("report", "--task", task)["patch_file"]], check=True)
        source = pathlib.Path(tmp, "ma/src/patch.rs")
        source.write_text(source.read_text().rstrip().removesuffix("}") + RUST_CASE)
        out = subprocess.run(["cargo", "test", "--offline", "--bins", "patch::tests"], cwd=f"{tmp}/ma", env={**os.environ, "CARGO_TARGET_DIR": str(STATE / "cham-target")}, capture_output=True, text=True, stdin=subprocess.DEVNULL)
        if "doc_lap" not in out.stdout:
            raise Stop("bài chấm riêng không chạy được: " + out.stderr[-400:])
        return out.returncode == 0


def rust(live, results):
    if not (live.repo / "Cargo.toml").exists():
        raise Stop("chưa có bản sao. Tạo bằng ntl improve workspace, rồi cài một lỗi và commit")
    # Chạy lại sau một bản vá trượt bài chấm riêng: gửi nhận xét như người review, không làm lại từ đầu.
    before = live.call("status")
    reviewing = before.get("status") == "DONE" and not graded(live, before["task_id"])
    tui = Tui(live)
    try:
        turn, _, seen = tui.ask(RUST_REVIEW if reviewing else RUST_ASK)
    finally:
        tui.close()
    task = turn["task_id"]
    report, verdict = live.call("report", "--task", task), live.call("improve", "check", task)
    clean = not subprocess.run(["git", "-C", live.repo, "status", "--porcelain"], capture_output=True).stdout
    events = [json.loads(l) for l in (STATE.parent / "tasks" / task / "events.jsonl").read_text().splitlines()]
    # "review" nghĩa là người phải tự đọc. Ở đây luôn thế, vì lỗi được cài bằng một commit sau commit gốc của bản sao.
    independent = report["status"] == "DONE" and graded(live, task)
    good = independent and verdict.get("verdict") in ("pass", "review") and clean
    results.add("L12-rust", good, "" if good else f"{report['status']}: {report['reason']}; bài chấm riêng: {independent}; {verdict.get('verdict')}: {verdict.get('reasons')}", verdict=verdict.get("verdict"), independent=independent, after_review=reviewing, files=report["changed_files"], rounds=report["rounds"], patch_in=report["patch_in"],
                tests=[f"{e['detail']['id']} {e['detail']['outcome']}" for e in events if e["event"] == "test"], tools=[e["detail"]["tool"] for e in events if e["event"] == "call"], repo=live.repo.name, **seen)


def models(live, results):
    link = max((l for l in live.links() if l["mock"] is False and l["card"] == "open"), key=lambda l: l["card_seen_at"], default=None)
    if not link:
        raise Stop("chưa có thẻ nào đang mở, chạy ca ask trước")
    tui = Tui(live, "--no-browser", "--", "--session", link["session"], command=["open", "--web"])
    tui.session = link["session"]
    names = {m: f"GPT Web Free {m.capitalize()}" for m in ("auto", "think")}

    def choose(mode):
        tui.term.keys("\x1b", 0.6)
        for char in "/models":
            tui.term.keys(char, 0.03)
        tui.term.pump(0.8)
        tui.term.keys("\r", 1.2)
        both = all(n in tui.term.screen() for n in names.values())
        for char in names[mode]:
            tui.term.keys(char, 0.02)
        tui.term.pump(0.8)
        tui.term.keys("\r", 1.5)
        return both
    try:
        other = "think" if live.mode == "auto" else "auto"
        both = choose(other)
        for char in "Yêu cầu này không được gửi đi":
            tui.term.keys(char, 0.01)
        tui.term.keys("\r", 6)
        unpaired = "chưaghépvớiđoạnchatnào" in flat(tui.term.screen()) or "chưaghép,khôngbiết" in flat(tui.term.screen())
        kept = tui.link()["last_turn"] == link["last_turn"]
        for _ in range(2):
            tui.term.keys("\x1b", 0.5)
        tui.term.pump(2)
        choose(live.mode)
        tag, a, b = secrets.token_hex(3), secrets.randbelow(900) + 100, secrets.randbelow(900) + 100
        _, screen, seen = tui.ask(f"Không cần đọc mã. Tính {a} + {b}. Trả lời đúng một dòng: {tag}-<kết quả>", 600)
        good = both and unpaired and kept and f"{tag}-{a + b}" in flat(screen)
        results.add("L5", good, "" if good else str([both, unpaired, kept]), both_in_models=both, other_mode_kept_out=unpaired and kept, **seen)
    finally:
        tui.close()


def two(live, results):
    keep = STATE / "second-session"
    other = keep.read_text() if keep.exists() else None
    mine = next((l for l in live.links() if l["mock"] is False and l["session"] != other), None)
    if not mine:
        raise Stop("chưa có phiên nào đã ghép, chạy ca code trước")
    # Hai phiên cần cây chính đã xanh. Bản vá của L4 vào repo mồi bằng ntl take, rồi script commit.
    task = mine["last_turn"]["task_id"]
    if live.call("report", "--task", task).get("can_take"):
        taken = live.call("take", "--task", task, "--yes")
        git = ["git", "-C", live.repo, "-c", "user.name=ntl", "-c", "user.email=ntl@localhost"]
        subprocess.run([*git, "commit", "-qam", "bản vá L4"], check=True)
        results.add("L4-take", taken.get("taken") is True, taken.get("message", ""), files=taken.get("files"))
    first = Tui(live, "--session", mine["session"])
    second = Tui(live, "--session", other) if other else Tui(live, "--new")
    second.session, first.session = other, mine["session"]
    # Mỗi terminal chỉ được nhìn phiên của chính nó.
    new = second.link
    second.link = lambda: new() if second.session else next((l for l in live.links() if l["session"] not in second.known), None)
    try:
        change = lambda word: f"Trong kho/gia.py, đổi docstring ở đầu tệp thành đúng: Giá và giảm giá, bản {word}. Không đổi gì khác. Chạy test rồi trả lời ngắn."
        (a, _, seen_a), (b, _, seen_b) = together((first.ask, change("MỘT")), (second.ask, change("HAI")))
        keep.write_text(second.session)
        overlap = min(a["trail"][-1][1], b["trail"][-1][1]) > max(next(at for s, at in t["trail"] if s == "SENT") for t in (a, b))
        reports = [live.call("report", "--task", t["task_id"]) for t in (a, b)]
        both = all(r["merge_state"] == "CONFLICT" for r in reports) and "bản MỘT" in reports[0]["diff"] and "bản HAI" in reports[1]["diff"]
        refused = live.call("take", "--task", a["task_id"], "--yes")
        chosen = live.call("take", "--task", a["task_id"], "--yes", "--prefer")
        late = live.call("take", "--task", b["task_id"], "--yes", "--prefer")
        text = (live.repo / "kho/gia.py").read_text()
        good = both and refused.get("error") == "CONFLICT" and chosen.get("taken") and late.get("error") == "CONFLICT" and "bản MỘT" in text and "bản HAI" not in text
        results.add("L11", good, "" if good else str([both, refused.get("error"), chosen.get("error"), late.get("error")]), overlapped=overlap, sends=[seen_a["sends"], seen_b["sends"]], clicks=[seen_a["clicks"], seen_b["clicks"]],
                    answer_s=[seen_a["answer_s"], seen_b["answer_s"]])
        subprocess.run(["git", "-C", live.repo, "checkout", "-q", "kho/gia.py"], check=True)

        tags = [secrets.token_hex(3) for _ in range(2)]
        essay = lambda tag: f"Không cần đọc mã. Viết khoảng 150 từ về kiểm thử phần mềm, dòng cuối là đúng chuỗi {tag}"

        def cancelled():
            before = (first.link() or {}).get("last_turn") or {}
            for char in essay(tags[0]):
                first.term.keys(char, 0.004)
            first.term.keys("\r", 0.5)
            end = time.time() + 120
            while time.time() < end:
                first.term.pump(0.3)
                turn = first.link()["last_turn"]
                if turn["id"] != before.get("id") and turn["state"] in ("SENT", "STARTED"):
                    break
            for _ in range(2):
                first.term.keys("\x1b", 0.4)
            end = time.time() + 20
            while first.link()["last_turn"]["state"] != "CANCELLED" and time.time() < end:
                first.term.pump(0.3)
            return first.link()
        mine, (_, theirs, seen) = together((cancelled,), (second.ask, essay(tags[1])))
        end = time.time() + 120
        while (left := first.link())["remote"] and time.time() < end:
            first.term.pump(1)
        good = mine["last_turn"]["state"] == "CANCELLED" and mine["remote"] == "REMOTE_CANCEL_UNKNOWN" and tags[1] in theirs and tags[0] not in theirs and flat(first.term.screen()).count(tags[0]) == 1
        results.add("L6", good, "" if good else mine["last_turn"]["state"], remote_after_cancel=mine["remote"], late_reply_refused=left["remote"] is None, other_answer_s=seen["answer_s"])
    finally:
        first.close()
        second.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--mode", choices=["auto", "think"], default="auto")
    parser.add_argument("--ntl", default=shutil.which("ntl"), help="binary ntl cần thử")
    parser.add_argument("--again", action="store_true")
    parser.add_argument("command", choices=["code", "ask", "image", "pdf", "two", "models", "ui", "rust", "read", "status"])
    args = parser.parse_args()
    if not args.ntl:
        parser.error("không thấy ntl trong PATH, dùng --ntl")
    kits = {"ui": ("trang", PAGE, "", PAGE_ASK), "rust": ("ban-sao-ntl", {}, "", RUST_ASK)}
    live = Live(args.ntl, args.mode, kits.get(args.command))
    results = Results(live)
    if args.command == "status":
        for row in results.all:
            print(row["result"], row["case"], row["mode"], row["version"], "bản này" if row["binary_sha256"] == live.sha else "bản khác", row["why"])
        return
    case = {"code": "L4", "ask": "L3", "image": "L10-anh", "pdf": "L10-pdf", "two": "L6", "models": "L5", "ui": "L10-ui", "rust": "L12-rust", "read": "L1"}[args.command]
    if results.done(case) and not args.again:
        print("BỎ QUA", case, args.mode, "đã PASS với đúng binary này")
        return
    try:
        {"code": code, "ask": ask, "image": image, "pdf": lambda *a: image(*a, pdf=True), "two": two, "models": models, "ui": ui, "rust": rust, "read": read}[args.command](live, results)
    except Stop as why:
        results.add(case, False, f"DỪNG: {why}")
        raise SystemExit(6)


if __name__ == "__main__":
    main()
