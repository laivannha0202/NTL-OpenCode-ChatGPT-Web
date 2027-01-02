#!/usr/bin/env python3
"""Regression checks for the self-contained historical report and the current evidence boundary."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from cases import ok
from live_budget import BudgetError, validate
from report_v622 import check_ids, verify_case, verify_manifest, IDS

ROOT = Path(__file__).resolve().parents[1]


def denied(name, function, *args):
    try:
        function(*args)
    except (ValueError, BudgetError):
        ok(True,name)
    else:
        ok(False,name)


with tempfile.TemporaryDirectory() as temp:
    fixture = Path(temp)/'clone'
    history = ROOT/'ban-giao-v6-2-1'
    copy = fixture/history.name
    shutil.copytree(history,copy)
    (fixture/'docs').mkdir()
    original=fixture/'docs/v6-2-report.json'
    shutil.copyfile(ROOT/'docs/v6-2-report.json',original)
    expected = ['bao-cao.json','ma-tran.md']
    for name in expected:
        (copy/name).unlink()
    cmd = [sys.executable,'-I',copy/'doi-chieu.py']
    subprocess.run(cmd,cwd=temp,check=True)
    ok(all((copy/name).read_bytes()==(history/name).read_bytes() for name in expected),'FIX-03 lịch sử: tái lập từng byte ngoài cwd không có thư mục V6.2')
    original.write_text('{"items":[]}')
    ok(subprocess.run(cmd,cwd=temp,capture_output=True).returncode!=0,'FIX-03 từ chối sửa snapshot lịch sử')

manifest = dict(binary_sha256='a'*64,source_sha='c'*40,source_tree='b'*40,source_clean=True,version='ntl 0.6.4',target='linux',parts_sha256={'live_tests':'d'*64})
build = dict(name='ntl',version='0.6.4',commit=manifest['source_sha'],target='linux')
ci = dict(tested_sha=manifest['source_sha'],tested_tree=manifest['source_tree'])
verify_manifest(build,manifest,ci)
denied('báo cáo từ chối SHA sai',verify_manifest,build,manifest,dict(ci,tested_sha='f'*40))
rows=[{'id':i} for i in IDS]
check_ids(rows)
for bad,name in [([], 'rỗng'),(rows[:-1],'thiếu ID'),(rows[:-1]+rows[:1],'lặp ID')]:
    denied('báo cáo từ chối ma trận '+name,check_ids,bad)
entry=dict(id='id',kind='prompt',case='ui',state='sent',turn='one',run_id='run',binary_sha256=manifest['binary_sha256'],mode='auto',at=1,fixture=None)
proof=dict(mode='auto',route_mode='auto',turn_id='one',mock=False,served_sha256=manifest['binary_sha256'],guard_isolation='loopback_only',
           ledger_ids=['id'],sends=1,reply_count=1,submit_tool_calls=1,shown_in_opencode_at=1,delivery_state='ANSWERED')
receipt=dict(mode='auto',case='ui',fixture=None,run_id='run',stage='CANDIDATE',evidence='REAL_WEB',route='protected',turns=[proof],
             initial=dict(mcp_candidate_transport=True,guard_status='READY'),result='FAIL',
             source_sha=manifest['source_sha'],binary_sha256=manifest['binary_sha256'],grader_sha256='d'*64)
verify_case(receipt,manifest,[entry])
pull = dict(proof, ledger_ids=['id','ctl'], send_path='MCP_PAIR_CONFIRM', sends=0, control_sends=1,
            trail=[[s,100] for s in ['QUEUED','DELIVERED','DELIVERY_UNKNOWN','ANSWERED']])
pair = [dict(entry,state='not_sent'),dict(entry,id='ctl',kind='control')]
verify_case(dict(receipt,turns=[pull]),manifest,pair)
denied('không có biên nhận ghép',verify_case,dict(receipt,turns=[pull]),manifest,pair[:1])
denied('không được tính hai lần giao',verify_case,dict(receipt,turns=[pull]),manifest,[entry,pair[1]])
for key,bad in [('mock',True),('route_mode','think'),('turn_id','stale'),('submit_tool_calls',2),('served_sha256','e'*64)]:
    denied('báo cáo từ chối bằng chứng sai '+key,verify_case,dict(receipt,result='PASS',turns=[dict(proof,**{key:bad})]),manifest,[entry])
for key in ['image_viewed','nonce_answers_correct']:
    denied('báo cáo từ chối '+key,verify_case,dict(receipt,result='PASS',image_viewed=key!='image_viewed',read_fixture=True,
                                                 nonce_answers_correct=key!='nonce_answers_correct'),manifest,[entry])
for key in ['binary_sha256','grader_sha256']:
    denied('báo cáo từ chối '+key,verify_case,dict(receipt,**{key:'e'*64}),manifest,[entry])
denied('từ chối replay cùng biên nhận, ID khác', validate,dict(schema=1,limit=20,entries=[entry,dict(entry,id='again')]))
