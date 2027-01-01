"""Synthetic grader inputs, never a live web report."""
import hashlib
import json
from cases import ok
from pdf_fixtures import fixtures
from pdf_grade import grade

_, kind, data, pages = next(row for row in fixtures() if row[0] == 'b')
digest = hashlib.sha256(data).hexdigest()
fixture = dict(kind=kind, answer=pages, sha256=digest)
text = json.dumps({'pages': pages})
attachments = [dict(kind='pdf_page', page=i, page_count=2, id=f'att_{i:012x}') for i in (1, 2)]
events = [dict(event='attachment_returned', detail=dict(turn_id='turn', receipt=dict(
    **a, width=980, height=800, mime='image/png', bytes=8000,
    source_sha256=digest, sha256=hashlib.sha256(str(a['page']).encode()).hexdigest()))) for a in attachments]
control = dict(turn_id='turn', fixture_sha256=digest, evidence='REAL_WEB', mock=False,
               requested_mode='auto', route_mode='auto', mode_source='UI_OBSERVED_FOR_TURN',
               attachments=attachments, events=events, final_text=text, displayed_text=text, reply_count=1)


def check(expected, **changes):
    result = grade(fixture, control | changes)
    ok(result['disposition'] == expected, 'PDF grader synthetic: ' + expected + ' ' + ','.join(changes), result)


check('PASS')
check('MISSING_REPLY', final_text=None, reply_count=0)
check('NOT_DISPLAYED', displayed_text=None)
check('WRONG_CONTENT', final_text=json.dumps({'pages': pages[::-1]}))
check('WRONG_FIXTURE_OR_ROUTE', route_mode='think')
check('WRONG_FIXTURE_OR_ROUTE', fixture_sha256='0' * 64)
check('INVALID_REPLY_COUNT', reply_count=2)
check('MODE_UNVERIFIED', mode_source='UNKNOWN')
check('NOT_REAL_WEB', mock=True)
check('NOT_REAL_WEB', evidence='SIMULATED')
check('MISSING_PAGE', events=[events[0], events[0]])
check('MISSING_PAGE', events=[events[0], dict(events[1], detail=dict(events[1]['detail'], turn_id='earlier'))])
check('MISSING_PAGE', attachments=attachments[:1])
