#!/usr/bin/env python3
"""Tổng hợp một lần từ thư mục bằng chứng đã lọc; không chạy Web hay sửa dữ liệu đầu vào."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import tarfile

from live_budget import validate, summary, unique_object

BASE = [f'P0-0{i}' for i in range(1, 5)] + [f'P1-0{i}' for i in range(1, 9)] + ['ATT-01','ATT-02'] + ['LOCAL-'+c for c in 'ABCD']
IDS = BASE + ['FIX-0'+str(i) for i in range(1,5)] + ['BUG-PDF-AUTO','BUG-TIME-20819'] + [f'L{i}' for i in range(14)] + [f'R{i}' for i in range(1,6)] + [f'U{i:02}' for i in range(1,11)]
# Local suites provide partial evidence only; neither a host refusal nor a mock proves a real answer.
GROUPS = {
    'web_auto web_think': 'P0-01 P0-02 P0-03 P0-04 P1-05 L0 L1 L2 L3 L4 L5 L6 L8 L9 R2 R3 R5',
    'cargo terminals': 'P1-01 P1-02 L10 R4', 'cargo tunnel': 'P1-03', 'dashboard opencode': 'P1-04 L12',
    'cargo': 'P1-06 L11 U07 U08', 'reports': 'P1-07 LOCAL-D BUG-PDF-AUTO', 'package': 'P1-08 U01 U05',
    'opencode': 'L7 U02 U03 U04 U09', 'no_actions package': 'LOCAL-B', 'package reports plugin': 'LOCAL-C L13',
}
CHECKS = {
    'FIX-01': ('fix_01_script_and_cli', 'fix_01_standalone_migration', 'fix_01_reject_unsafe'),
    'FIX-02': ('FIX-02 cài lần đầu', 'FIX-02 xung đột', 'FIX-02 sai hash', 'FIX-02 gỡ'),
    'FIX-03': ('FIX-03 lịch sử', 'FIX-03 từ chối'), 'FIX-04': ('FIX-04',),
    'BUG-TIME-20819': ('unknown_card_time_is_not_the_epoch',),
    'ATT-01': ('direct_and_tray_files_have_one_limit', 'a_decompression_bomb_is_refused'),
    'ATT-02': ('files_chosen_for_one_mode', 'a_tray_outlives_a_hand_over', 'a_full_disk_at_any_step'),
    'U05': ('u05_signed_tick_switches_only_when_on_and_unpinned',),
    'U06': ('u06_feed_rejects_bad_origin_content_and_replay',),
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream,'sha256').hexdigest()


def read(path):
    return json.loads(path.read_bytes(),object_pairs_hook=unique_object)


def check_ids(rows):
    require(len(rows)==len(IDS) and {r['id'] for r in rows}==set(IDS),'thiếu hoặc trùng ID ma trận')


def verify_manifest(build, manifest, ci):
    require(re.fullmatch('[0-9a-f]{40}',build['commit']) and build['commit']==manifest['source_sha']==ci['tested_sha']
            and manifest['source_tree']==ci['tested_tree'] and manifest['source_clean'] is True,'sai SHA nguồn')
    require(build['name']=='ntl' and manifest['version']=='ntl '+build['version'] and build['target']==manifest['target'],'sai phiên bản')
    require(re.fullmatch('[0-9a-f]{64}',manifest['binary_sha256']),'sai hash binary')


def verify_case(row, manifest, entries):
    require(row['source_sha']==manifest['source_sha'] and row['binary_sha256']==manifest['binary_sha256'],'khác ứng viên')
    require(row['grader_sha256']==manifest['parts_sha256']['live_tests'],'khác bộ chấm')
    require(row['stage']=='CANDIDATE' and row['evidence']=='REAL_WEB' and row['route']=='protected'
            and row['initial']['mcp_candidate_transport'] is True and row['initial']['guard_status']=='READY','sai loại host')
    require(row['turns'] and row['mode'] in ('auto','think'), 'thiếu lượt hoặc mode')
    for proof in row['turns']:
        require(proof['mode']==proof['route_mode']==row['mode'],'nhầm mode')
        require(proof['mock'] is False and proof['guard_isolation']=='loopback_only'
                and proof['served_sha256']==manifest['binary_sha256'],'host hoặc guard không đúng')
        same = [e for e in entries if e['turn']==proof['turn_id'] and e['mode']==row['mode'] and e['id'] in proof['ledger_ids']
                and e['case']==row['case'] and e['binary_sha256']==row['binary_sha256'] and e['run_id']==row['run_id']]
        pulled = proof.get('send_path') == 'MCP_PAIR_CONFIRM'
        matches = [e for e in same if e['kind']=='prompt' and e['state']==('not_sent' if pulled else 'sent')
                   and e['fixture']==row['fixture']]
        require(proof['turn_id'] and len(matches)==1 and proof['sends']==int(not pulled),'không có một biên nhận đúng lượt')
        if pulled:
            require(row['mode']=='auto' and proof['control_sends']==1 and len(same)==2
                    and any(e['kind']=='control' and e['state']=='sent' for e in same)
                    and proof['delivery_state']=='ANSWERED' and proof.get('submit_tool_calls')==1
                    and [s[0] for s in proof['trail']] in (['QUEUED','DELIVERED','DELIVERY_UNKNOWN','ANSWERED'],
                                                          ['QUEUED','DELIVERED','DELIVERY_UNKNOWN','STARTED','ANSWERED']),
                    'thiếu xác nhận MCP hoặc gửi trùng qua thẻ')
        if row['mode']=='think':
            require(proof['mode_source'] in ('HOST_CONFIRMED_FOR_TURN','UI_OBSERVED_FOR_TURN'),'không có bằng chứng Think')
        if row['result'] in ('PASS','PARTIAL'):
            require(proof['reply_count']==proof['submit_tool_calls']==1 and proof['shown_in_opencode_at']
                    and proof['delivery_state']=='ANSWERED','thiếu câu trả lời hoặc nộp lặp')
    if row['case'] in ('ui','paired-ui') and row['result'] in ('PASS','PARTIAL'):
        from live_v6 import ui_correct
        require(all(row[k] is True for k in ('image_viewed','read_fixture','nonce_answers_correct','tui_visible','tests_red',
                                             'tests_green','independent_test','new_test','main_tree_unchanged'))
                and row['patch_files'] and row['patch_in']=='WORKTREE' and row['before'][0]['overflow']>0
                and ui_correct(row['before'],row['after']), 'thiếu kiểm chứng UI, ảnh hoặc nonce')


def build_report(root):
    build, manifest, ci, budget = (read(root/name) for name in ['BUILD.json','candidate.json','ci-local.json','budget.json'])
    verify_manifest(build,manifest,ci)
    validate(budget)
    archive = root/f"ntl-{build['version']}-linux-x86_64.tar.gz"
    package_hash = digest(archive)
    require(package_hash+'  '+archive.name in (root/'SHA256SUMS').read_text().splitlines(),'sai hash gói')
    with tarfile.open(archive,'r:gz') as tar:
        for name,expected in [('ntl',manifest['binary_sha256']),('BUILD.json',digest(root/'BUILD.json')),('scripts/report_v622.py',digest(Path(__file__)))]:
            member = tar.getmember(archive.name[:-7]+'/'+name)
            require(member.isfile() and member.size<=256<<20,'thành phần gói không hợp lệ')
            with tar.extractfile(member) as stream:
                require(hashlib.file_digest(stream,'sha256').hexdigest()==expected,'khác '+name)
    logs = [json.loads(line,object_pairs_hook=unique_object) for line in (root/'cases.jsonl').read_text().splitlines()]
    from cases import total
    aggregate = total(logs)
    require(logs and all(aggregate[k]==ci[k] for k in ['counts','suites','result']), 'sổ CI không khớp')
    passed = [r['case'] for group in logs if not group['exit_code'] for r in group['cases'] if r['verdict']=='PASS']
    facts = read(root/'status.json') if (root/'status.json').is_file() else {}
    if facts:
        require(facts['binary_sha256']==manifest['binary_sha256'],'trạng thái sai binary')
    counters = summary(budget)
    rows = {}
    for key in IDS:
        rows[key] = dict(id=key,source_sha=build['commit'],binary_sha256=manifest['binary_sha256'],grader_sha256=digest(Path(__file__)),
                         status='NOT_RUN',kind='UNKNOWN',mode=None,mode_source='UNKNOWN',route=None,fixture=None,
                         clicks=None,pastes=None,scrolls=None,approvals=None,control_sends=None,sends=None,received=None,
                         submissions=None,applies=None,elapsed_ms=None,evidence=None,reason='Chưa có bằng chứng đúng build')
    if ci['result']=='PASS':
        for groups, keys in GROUPS.items():
            if all(ci['suites'].get(name,0)>0 for name in groups.split()):
                for key in keys.split():
                    complete = key in ('LOCAL-B','LOCAL-C','L13')
                    kind = 'STATIC' if complete else 'REAL_TUI_MOCK_HOST' if 'web_auto' in groups or 'opencode' in groups or 'terminals' in groups else 'SIMULATED'
                    rows[key].update(status='PASS' if complete else 'PARTIAL',kind=kind,evidence='cases.jsonl: '+groups,
                                     reason='CI cục bộ, không suy ra hoạt động Web hoặc cấu hình người dùng')
        for key,fragments in CHECKS.items():
            if all(any(fragment in name for name in passed) for fragment in fragments):
                rows[key].update(status='PASS',kind='SIMULATED',evidence='cases.jsonl: '+', '.join(fragments),
                                 reason='Chỉ phạm vi hồi quy offline đã ghi')
    if facts.get('actions_enabled') is False:
        rows['LOCAL-A'].update(status='PASS',kind='STATIC',evidence='status.json',reason='GitHub API: Actions disabled')
    elif facts.get('actions_enabled') is True:
        rows['LOCAL-A'].update(status='FAIL',kind='STATIC',evidence='status.json',reason='GitHub API: Actions enabled')
    else:
        rows['LOCAL-A'].update(status='BLOCKED',reason='REMOTE_UNVERIFIED')
    if facts.get('native')=='NATIVE_UNPROTECTED':
        rows['U02'].update(status='BLOCKED',kind='STATIC',reason='NATIVE_UNPROTECTED; chỉ dùng launcher bảo vệ',evidence='status.json')
    if facts.get('installation'):
        rows['U10'].update(status='PARTIAL',kind='STATIC',reason=facts['installation'],evidence='status.json')
    if facts.get('blockers'):
        rows['R1'].update(status='BLOCKED',kind='STATIC',mode='auto',route='ntl go',reason='; '.join(facts['blockers']),evidence='status.json')
    seen = set()
    if (root/'receipts.json').is_file():
        receipts = read(root/'receipts.json')
        require(receipts,'sổ biên nhận rỗng')
        for event in receipts:
            verify_case(event,manifest,budget['entries'])
            for turn in event['turns']:
                require(turn['turn_id'] not in seen,'biên nhận lặp')
                seen.add(turn['turn_id'])
            for key in event['ids']:
                if key not in rows:
                    continue
                row = rows[key]
                proofs = event['turns']
                row.update(status='FAIL' if 'FAIL' in (row['status'],event['result']) else 'PARTIAL',
                           kind='REAL_WEB',route=event['route'],mode=event['mode'],mode_source=event['mode_source'],
                           fixture=event['repo_alias'],evidence='receipts.json',reason=event['why'] or 'Chưa đủ hai chiều')
                for field in ['sends','control_sends','received','submissions','elapsed_ms']:
                    values = {'sends':[event['sends']], 'control_sends':[event['control_sends']],
                              'received':[p.get('reply_count') for p in proofs],
                              'submissions':[p.get('submit_tool_calls') for p in proofs],
                              'elapsed_ms':[round(p['elapsed_s']*1000) for p in proofs]}[field]
                    if None not in values:
                        row[field] = (row[field] or 0) + sum(values)
    items=list(rows.values()); check_ids(items)
    return dict(schema=1,source_sha=build['commit'],binary_sha256=manifest['binary_sha256'],package_sha256=package_hash,
                budget=counters,ci=ci['counts'],observations=facts,items=items)


def write_report(root):
    report=build_report(root)
    lines=['# V6.2.2 — '+report['source_sha'],'','Số trống là chưa đo. PASS chỉ thuộc loại bằng chứng đã nêu. Không cộng lặp các ca chéo.','',
           '|ID|Kết quả|Loại|Bằng chứng|Phạm vi|','|---|---|---|---|---|']
    for row in report['items']:
        lines.append('| '+' | '.join(str(row[k] or '—').replace('|','/') for k in ('id','status','kind','evidence','reason'))+' |')
    output = {root/'bao-cao.json':json.dumps(report,ensure_ascii=False,indent=2)+'\n',root/'ma-tran.md':'\n'.join(lines)+'\n'}
    for path,text in output.items():
        require(not path.is_symlink() and (not path.exists() or path.read_bytes()==text.encode()),'không ghi đè kết quả khác')
    for path,text in output.items():
        if not path.exists():
            with path.open('x') as out:
                out.write(text)


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('folder',type=Path)
    write_report(p.parse_args().folder.resolve(strict=True))
