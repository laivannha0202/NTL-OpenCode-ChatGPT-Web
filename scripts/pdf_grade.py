#!/usr/bin/env python3
"""Grade frozen synthetic PDF attempts from local captures; never contacts the host."""
import argparse
import hashlib
import json
import re
from pathlib import Path

SHA = re.compile(r'[0-9a-f]{64}\Z')
ID = re.compile(r'att_[0-9a-f]{12}\Z')


def answer(text):
    if not isinstance(text, str):
        return None
    fenced = re.fullmatch(r'\s*```(?:json)?\s*\n(.*?)\n```\s*', text, re.DOTALL)

    def unique(pairs):
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError('duplicate JSON keys')
        return obj

    try:
        obj = json.loads(fenced[1] if fenced else text, object_pairs_hook=unique)
    except ValueError:
        return None
    if not isinstance(obj, dict) or set(obj) != {'pages'} or not isinstance(obj['pages'], list):
        return None
    rows = obj['pages']
    if not all(isinstance(row, dict) and type(row.get('page')) is int and
               ('blank' not in row or type(row['blank']) is bool) for row in rows):
        return None
    return rows


def grade(fixture, obs):
    if fixture['kind'] == 'reject':
        return {'disposition': 'PASS' if obs.get('admission_error') == fixture['answer'] and not obs.get('turn_id') else 'BAD_REJECTION'}
    pages = fixture['answer']
    mode = obs.get('requested_mode')
    route_matches = mode in ('auto', 'think') and obs.get('route_mode') == mode
    mode_source = obs.get('mode_source', 'UNKNOWN')
    mode_confirmed = mode_source in {'HOST_CONFIRMED_FOR_TURN', 'UI_OBSERVED_FOR_TURN', 'USER_CONFIRMED_FOR_TURN'}
    fixture_matches = obs.get('fixture_sha256') == fixture['sha256']
    turn = obs.get('turn_id')
    expected = {}
    for row in obs.get('attachments', []):
        page, id_ = row.get('page'), row.get('id', '')
        if row.get('kind') == 'pdf_page' and type(page) is int and ID.fullmatch(id_) and row.get('page_count') == len(pages):
            if page in expected or id_ in expected.values():
                expected.clear()
                break
            expected[page] = id_
    staged = set(expected) == {row['page'] for row in pages}
    requested, full, cropped = set(), set(), set()
    text = False
    for event in obs.get('events', []):
        d = event.get('detail', {})
        if not turn or d.get('turn_id') != turn:
            continue
        r = d.get('receipt', {})
        id_ = r.get('id')
        if event.get('event') == 'attachment_requested' and id_ in expected.values():
            requested.add(id_)
        if event.get('event') != 'attachment_returned' or r.get('source_sha256') != fixture['sha256']:
            continue
        if not SHA.fullmatch(r.get('sha256', '')) or not 0 < r.get('bytes', 0) <= 2 * 1024 * 1024:
            continue
        if r.get('kind') == 'pdf_text' and r.get('mime') == 'text/plain':
            text |= any(row.get('kind') == 'pdf_text' and row.get('id') == id_ for row in obs.get('attachments', []))
            continue
        page, w, h = r.get('page'), r.get('width', 0), r.get('height', 0)
        if (r.get('kind') != 'pdf_page' or type(page) is not int or expected.get(page) != id_
                or r.get('page_count') != len(pages) or r.get('mime') not in ('image/png', 'image/jpeg')
                or not 0 < w <= 2304 or not 0 < h <= 2304):
            continue
        rect = r.get('region')
        if rect is None and max(w, h) <= 1568:
            full.add(page)
        elif isinstance(rect, dict) and set(rect) == {'x', 'y', 'width', 'height'} and all(type(v) is int for v in rect.values()):
            x, y, width, height = (rect[k] for k in ('x', 'y', 'width', 'height'))
            if x >= 0 and y >= 0 and width > 0 and height > 0 and x + width <= 1000 and y + height <= 1000:
                cropped.add(page)
    final = obs.get('final_text')
    present = isinstance(final, str) and bool(final.strip())
    correct = answer(final) == pages
    shown = present and answer(obs.get('displayed_text')) is not None and answer(obs.get('displayed_text')) == answer(final)
    enough = staged and full == set(expected)
    if obs.get('evidence') != 'REAL_WEB' or obs.get('mock') is not False:
        disposition = 'NOT_REAL_WEB'
    elif not fixture_matches or not route_matches or not turn:
        disposition = 'WRONG_FIXTURE_OR_ROUTE'
    elif not present:
        disposition = 'MISSING_REPLY'
    elif obs.get('reply_count') != 1:
        disposition = 'INVALID_REPLY_COUNT'
    elif not enough:
        disposition = 'PDF_TEXT_ONLY' if text and not full else 'MISSING_PAGE'
    elif not correct:
        disposition = 'WRONG_CONTENT'
    elif not shown:
        disposition = 'NOT_DISPLAYED'
    elif not mode_confirmed:
        disposition = 'MODE_UNVERIFIED'
    else:
        disposition = 'PASS'
    return {'disposition': disposition, 'mode_source': mode_source, 'mode_confirmed': mode_confirmed,
            'requested_pages': len(requested), 'full_pages_returned_locally': sorted(full), 'cropped_pages_returned_locally': sorted(cropped),
            'all_pages_returned_locally': enough, 'text_layer_returned': text, 'final_present': present,
            'content_correct': correct, 'display_matches_final': bool(shown)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('fixture_folder', type=Path)
    parser.add_argument('private_oracle', type=Path)
    parser.add_argument('observations', type=Path, help='JSON array; one row per attempted preselected route and fixture')
    args = parser.parse_args()
    manifest = json.loads((args.fixture_folder / 'manifest.json').read_text())
    oracle = json.loads(args.private_oracle.read_text())
    keys = {(fixture, mode) for mode, names in manifest['live_plan'].items() for fixture in names}
    results = []
    for obs in json.loads(args.observations.read_text()):
        name, mode = obs.get('fixture'), obs.get('requested_mode')
        if (name, mode) not in keys:
            parser.error('unknown or duplicate fixture/mode; retries cannot replace a failed live attempt')
        keys.remove((name, mode))
        frozen = manifest['fixtures'][name]
        blob = (args.fixture_folder / frozen['file']).read_bytes()
        entry = oracle[name]
        if hashlib.sha256(blob).hexdigest() != frozen['sha256'] or any(entry[k] != v for k, v in frozen.items()):
            parser.error('frozen fixture or oracle checksum mismatch')
        results.append({'fixture': name, 'requested_mode': mode, **grade(entry, obs)})
    print(json.dumps({'attempts': results, 'not_run': sorted(keys)}, indent=2))
    return int(bool(keys) or any(row['disposition'] != 'PASS' for row in results))


if __name__ == '__main__':
    raise SystemExit(main())
