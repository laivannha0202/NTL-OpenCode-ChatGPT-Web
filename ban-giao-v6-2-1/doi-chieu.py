#!/usr/bin/python3 -I
"""Tổng hợp đúng biên bản cục bộ; không tự nâng trạng thái nghiệm thu Web."""
import json, hashlib
from pathlib import Path

here = Path(__file__).resolve().parent
load = lambda p: json.loads((here / p).read_text())
history = (here.parent / 'docs/v6-2-report.json').read_bytes()
if hashlib.sha256(history).hexdigest() != 'f2159f18716ea65a29edcc828623456d406b54b9de14ea5d0c047fb8f99dfd83':
    raise SystemExit('Sai SHA256 báo cáo lịch sử V6.2')
old = json.loads(history)
if old['schema_version'] != 2 or old['candidate']['version'] != 'ntl 0.6.2' or len({r['id'] for r in old['items']}) != 37:
    raise SystemExit('Báo cáo V6.2 sai phiên bản hoặc thiếu ID')
ci = load('ci-local.json')
sha = ci['tested_sha']
assert ci['result'] == 'PASS' and load('BUILD.json')['commit'] == sha
archive = here / 'ntl-0.6.3-linux-x86_64.tar.gz'
with archive.open('rb') as src:
    digest = hashlib.file_digest(src, 'sha256').hexdigest()
assert digest + '  ' + archive.name in (here/'SHA256SUMS').read_text()
prior = {r['id']: r for r in old['items']}
rows = []

def row(id, status, kind, evidence, reason, mode='auto/think'):
    rows.append(dict(id=id, tested_sha=sha, kind=kind, status=status, mode=mode, mode_source='UNKNOWN',
                     grader='doi-chieu.py:1', account=None, fixture=None, user_actions=None, sends=None,
                     submissions=None, applies=None, elapsed_ms=None, evidence=evidence, limits=reason,
                     prior=prior.get(id, {}).get('status'), title=prior.get(id, {}).get('title')))

for name in list(prior)[:18]:
    if name=='LOCAL-A': row(name,'BLOCKED','STATIC','Không đổi thiết lập GitHub','REMOTE_UNVERIFIED','—')
    elif name.startswith('LOCAL-'): row(name,'PASS','STATIC','ci-local.json: '+{'LOCAL-B':'no_actions','LOCAL-C':'package, package_test','LOCAL-D':'reports, check_docs'}[name],'Kiểm cục bộ, không suy ra trạng thái GitHub','—')
    elif name in ('ATT-01','ATT-02'): row(name,'PASS','SIMULATED','tests/attach.rs, tests/v61.rs, tests/v62.rs','Không phải đường clipboard và host thật')
    elif prior[name]['status']=='PARTIAL': row(name,'PARTIAL','SIMULATED','Đối chiếu '+{'P0-02':'L0/L5/R1','P0-04':'L6/L9/R3','P1-01':'L10/R4','P1-03':'L11/R5','P1-06':'L4/L12'}[name],'Thiếu nghiệm thu Web của bản này')
    else: row(name,'NOT_RUN','PRIOR_VERSION','V6.2: '+prior[name]['status'],'Chưa tái chứng minh toàn bộ điều kiện cũ trên Web mới')

S='SIMULATED'; T='REAL_TUI_MOCK_HOST'; A='STATIC'
long_run = load('soak-sau-sua.json')
assert long_run['evidence']=='MOCK' and long_run['minutes']>=60 and long_run['sessions']==8 and long_run['projects']==4
assert long_run['binary_sha256']==load('soak-court.json')['binary_sha256']
assert long_run['turns']>0 and long_run['faults']['đứng hình 20 giây']>0
clean = (long_run['turns']==long_run['unique_ids'] and long_run['exit']==0
         and not any(long_run[field] for field in ('lost','doubled','foreign','bad_count')))
stats = 'Sau sửa {minutes} phút, {unique_ids} ID; mất {lost}, trùng {doubled}, lẫn {foreign}'.format(**long_run)
for i,(status,kind,evidence,why) in enumerate([
 ('PARTIAL',S,'browser, web_auto, web_think','Chưa có bằng chứng Think từng tin và repo mới dùng tài khoản thật'),
 ('BLOCKED',S,'Tách ping khỏi quyền đọc trong tests/profile.rs','Tổng đài cũ; chưa kiểm nonce qua host thật'),
 ('PARTIAL',T,'web_auto, web_think','Không tính host mồi là phản hồi Web'),
 ('PARTIAL',T,'web_auto, web_think: go, resume','Chưa có hai tin Think thật liên tiếp'),
 ('PARTIAL',S,'tests/harness.rs: synthetic_self_repair','Phản hồi test thật, người viết patch mô phỏng; chưa chứng minh tự chữa tự nhiên'),
 ('PARTIAL',T,'/models, chuyển hai chiều, kiểm Think không có bằng chứng','Chưa có mode từng tin trên Web'),
 ('PARTIAL',S,'tests/manual.rs, web_auto, web_think','Hủy máy không chứng minh host dừng'),
 ('PARTIAL',T,'opencode, đối chứng bẫy và launcher','Không bao phủ server opencode dùng chung; không suy ra hóa đơn'),
 ('PARTIAL',S,'the-nen.json: Brave thật + relay.html, Xvfb/xfwm4, 665 giây che và 665 giây thu nhỏ','Host mồi; chưa kiểm host ChatGPT tháo thẻ, chat dài hoặc bỏ tải'),
 ('PARTIAL' if clean else 'FAIL',S,'Soak trước sửa FAIL 18/4899; '+stats,'Host mồi. Khóa hơn 5 phút, mất mạng vật lý và suspend thật không suy từ soak.'),
 ('PARTIAL',T,'terminals, tests/attach.rs, ui/controls.json, pdf-plan.json','Xephyr không phải desktop đang dùng; không gọi mô hình đọc PDF'),
 ('PARTIAL',S,'tests/profile.rs, tests/harness.rs','Hai tài khoản thật và overlap Web NOT_RUN'),
 ('PARTIAL',S,'dashboard, tests/context.rs, tests/harness.rs','Chưa thấy tự chữa sau patch sai tự nhiên'),
 ('PASS',A,'ci-local.json, BUILD.json, SHA256SUMS','Không có workflow local; không kết luận Actions từ xa')]):
    row(f'L{i}',status,kind,evidence,why)
for i,(status,kind,evidence,why) in enumerate([
 ('BLOCKED',T,'Ảnh mồi trước/sau, UI tham chiếu','NATIVE_UNPROTECTED; không có patch do GPT tạo'),
 ('PARTIAL',S,'browser: cửa sổ theo phiên và thẻ đã lưu','Chưa đảo hai repo trên Web'),
 ('PASS',S,'tests/v61.rs: an_answer_that_was_stored_but_not_shown_is_read_again_without_a_new_turn; tests/manual.rs','Chỉ phạm vi host mồi'),
 ('PARTIAL',S,'tests/attach.rs, tests/v62.rs','Điểm ngắt chỉ dùng debug; chưa nhận ảnh qua host thật'),
 ('PARTIAL',S,'opencode, profile, tunnel, modes','Chưa có quota hoặc login hết hạn thật')],1): row(f'R{i}',status,kind,evidence,why)
for i,(status,kind,evidence,why) in enumerate([
 ('PARTIAL',S,'user_install_test.py; package_test','JSON/JSONC riêng; không đăng ký provider vào server chung'),
 ('BLOCKED',T,'terminals, web_auto, web_think','Chỉ đường bảo vệ; không có phép thử native đủ điều kiện'),
 ('PARTIAL',S,'opencode_test.py: đổi dấu vết','Không có hai bản chính thức A/B được kiểm'),
 ('PARTIAL',T,'opencode-check, bẫy provider, dấu vết binary','Không hứa tương thích API tương lai'),
 ('PASS',S,'tests/update.rs U05; thu-nguon.sh; thu-lich.py và lich-local.json','UPDATE_LOCAL_FIXTURE; timer systemd thật, bộ điều khiển 0.6.3, không phải nguồn Internet'),
 ('PASS',S,'tests/update.rs U06, archive và chữ ký','Nguồn thử riêng'),
 ('PARTIAL',S,'tests/update.rs U07: tranh khóa và phiên bận','Chưa đo tất cả điểm ghi đồng thời ngoài thực tế'),
 ('PARTIAL',S,'tests/update.rs U08: gián đoạn và cách ly','Không cắt điện hoặc làm đầy đĩa thật'),
 ('PARTIAL',T,'opencode-check và bẫy độc lập','Không đo hóa đơn'),
 ('PARTIAL',A,'STAGED 0.6.3, dự phòng 0.6.2; tác vụ chờ sau phiên; CAP-NHAT.md','DEFERRED_BUSY, chưa kích hoạt launcher hoặc provider native')],1): row(f'U{i:02d}',status,kind,evidence,why,'—')
assert len(set(r['id'] for r in rows))==47
timer = load('lich-local.json')
assert timer['kind']=='UPDATE_LOCAL_FIXTURE' and timer['result']=='PASS' and timer['after']=='0.6.3'
assert timer['before']==timer['rollback']=='0.6.2' and timer['positive_control'] and timer['guard_trap_requests']==0
background = load('the-nen.json')
assert background['kind']=='REAL_BRAVE_MOCK_HOST' and background['web_sends']==0
assert timer['contract']['mcp_app_sha256']==background['relay_sha256']
assert all(background[k]['seconds']>=660 and background[k]['calls']>0 for k in ('covered','minimized'))
report=dict(tested_sha=sha, package_sha256=digest, real_web_sends=0, real_pdf={'auto':0,'think':0},
            timer_fixture=timer, browser_fixture=background,
            api_cost='UNKNOWN', native='NATIVE_UNPROTECTED', think='WAITING_FOR_THINK', items=rows,
            installation={'version':'0.6.3','status':'STAGED','activation':'DEFERRED_BUSY','active':None,
                          'feed':'NO_TRUSTED_FEED','auto':False,'opencode':'2.7.0','guard':load('opencode-check.json')},
            soak={name:{k:v for k,v in load(name).items() if k!='bad'} for name in ['soak.json','soak-court.json','soak-sau-sua.json']},
            bugs={'BUG-TIME-20819':'PASS (SIMULATED)','BUG-PDF-AUTO':'PARTIAL (no REAL_WEB)'})
(here/'bao-cao.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
lines=['# Nghiệm thu V6.2.1 — '+sha,'','0 tin Web mới. Cột cũ chỉ là V6.2. Ô trống hoặc null: chưa đo; không phải số 0. PASS chỉ áp dụng trong loại kiểm ghi ở cùng dòng. Xem chi tiết và SHA trong bao-cao.json, tổng không cộng trùng ở ci-local.json.','','|ID|Cũ|Đợt này|Loại|Bằng chứng|Giới hạn|','|---|---|---|---|---|---|']
for r in rows:
    lines.append('| '+' | '.join(str(r[k] or '—') for k in ('id','prior','status','kind','evidence','limits'))+' |')
(here/'ma-tran.md').write_text('\n'.join(lines)+'\n')
