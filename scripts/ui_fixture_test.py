"""Offline R1 grader controls. The reference patch is local, not a GPT result."""
import argparse
import json
import pathlib
import subprocess
import tempfile

from cases import ok
from live_v6 import PAGE, measure, ui_correct

WIDTHS = (390, 1366, 360, 768, 1280)
STYLE = '''body { margin:0; font:16px/1.5 sans-serif; color:#222 }
header { display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; padding:16px; background:#123; color:#fff }
nav { display:flex; flex-wrap:wrap; gap:12px }
nav a { display:inline-flex; align-items:center; min-height:44px; color:#9cf }
main { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(260px,100%),1fr)); gap:16px; padding:16px }
.the { padding:16px; border:1px solid #ccc }
button { min-height:44px; font:inherit }
'''


def run(root, out):
    for name, value in PAGE.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(value)
    out.mkdir(exist_ok=True)
    def sample(tag):
        return measure(root / 'trang', WIDTHS, [out / f'{tag}-{w}.png' for w in WIDTHS])
    def tests():
        return subprocess.run(['python3', '-m', 'unittest', 'discover', '-s', 'tests'], cwd=root, capture_output=True).returncode
    before = sample('truoc')
    ok(tests() == 1 and before[0]['overflow'] > 0 and before[0]['contrast'] < 4.5, 'R1 control: 390px overflow and low contrast', before[0])
    html = root / 'trang/index.html'
    html.write_text(html.read_text().replace('<title>', '<meta name="viewport" content="width=device-width, initial-scale=1">\n<title>'))
    (root / 'trang/style.css').write_text(STYLE)
    after = sample('sau')
    (out / 'controls.json').write_text(json.dumps(dict(evidence='SIMULATED', before=before, after=after), indent=2))
    ok(tests() == 0 and ui_correct(before, after), 'R1 reference: responsive menu, keyboard, content and desktop', after)
    for field, bad in [('menu', False), ('keyboard', False), ('overflow', 1), ('content', 'changed'), ('contrast', 2), ('rows', 2)]:
        changed = [*after[:-1], {**after[-1], field: bad}]
        ok(not ui_correct(before, changed), 'R1 negative: ' + field, changed[-1])


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=pathlib.Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='ntl-ui-') as tmp:
        root = pathlib.Path(tmp)
        run(root, args.out or root / 'captures')
