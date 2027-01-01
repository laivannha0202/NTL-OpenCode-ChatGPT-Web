#!/usr/bin/env python3
"""U01. Exercise the config transaction in a disposable home, without running the system updater."""
import importlib.util
import os
from pathlib import Path
import tempfile
from cases import ok


def load(home):
    os.environ['HOME'] = str(home)
    for key in list(os.environ):
        if key.startswith(('OPENCODE_', 'XDG_', 'NTL_')) and key != 'NTL_CASES':
            del os.environ[key]
    spec = importlib.util.spec_from_file_location('installer', Path(__file__).with_name('user-install.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.STATE.mkdir(mode=0o700, parents=True)
    return module


with tempfile.TemporaryDirectory() as base:
    for kind, text in [('json', '{"plugin":["other"],"update":"notify","custom":{"update":false}}'),
                       ('jsonc', '{\n// giữ lại\n"plugins":["other",],"url":"https://a.test/*,]*/",\n}'),
                       ('jsonc', '{/*a*/"update" /*here*/: "disable", "theme":"x",}'), ('absent', None)]:
        home = Path(tempfile.mkdtemp(dir=base))
        app = load(home)
        config = app.CONFIG / 'opencode' / ('opencode.jsonc' if kind == 'jsonc' else 'opencode.json')
        config.parent.mkdir(parents=True)
        if text:
            config.write_text(text)
        record = {}
        app.configure(record, False)
        installed = config.read_bytes()
        app.configure(record, False)
        ok(config.read_bytes() == installed and app.parse(installed.decode(), kind == 'jsonc')[0]['update'] == 'auto',
           f'U01 {kind}: bật lặp không nhân đôi')
        app.configure(record, True)
        ok((config.read_text() if config.exists() else None) == text, f'U01 {kind}: hoàn tác khớp byte')
        app.configure(record, False)
        changed = config.read_text().replace('{', '{"manual":123,', 1)
        config.write_text(changed)
        app.configure(record, True)
        expected = app.parse(text or '{}', kind == 'jsonc')[0] | {'manual': 123}
        ok(app.parse(config.read_text(), kind == 'jsonc')[0] == expected and ('// giữ lại' not in changed or '// giữ lại' in config.read_text()),
           f'U01 {kind}: giữ thay đổi khác sau cài')
        app.configure(record, False)
        manual = config.read_text().replace('"auto"', '"disable"')
        config.write_text(manual)
        app.configure(record, True)
        ok(config.read_text() == manual, f'U01 {kind}: không ghi đè update sửa tay')
    for bad in ['{"update":"auto","update":"disable"}', '{broken:', '{"update":null}', '[]']:
        config.write_text(bad)
        try:
            app.configure({}, False)
        except (SystemExit, ValueError):
            ok(config.read_text() == bad, 'U01 từ chối cấu hình mơ hồ hoặc hỏng')
        else:
            raise AssertionError('accepted invalid config')
