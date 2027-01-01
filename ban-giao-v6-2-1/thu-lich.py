#!/usr/bin/python3 -I
"""U05/U09: systemd user timer thật, HOME và feed tạm. Không thay cấu hình máy."""
import hashlib
import json
import os
from pathlib import Path
import secrets
import select
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent
OLD = ROOT.parent / 'ban-giao-v6-2/ntl-0.6.2-linux-x86_64.tar.gz'
NEW = ROOT / 'ntl-0.6.3-linux-x86_64.tar.gz'


def digest(file):
    with file.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def test(work):
    require(digest(OLD) == 'd7cfb7d23ea7144a2d0c9a92b04ec17de4b75d2d57a1d4039d0a156d0d419e20', 'Sai gói A')
    require(digest(NEW) == '7cf53e8f8d7a7b73f0d3d6c2aceaa18d7963585e2e1966bfbf9034c71f0779a4', 'Sai gói B')
    oc = Path(shutil.which('opencode')).resolve(strict=True)
    require(digest(oc) == 'bf3ddd8cf109662af4653847461b6e557dc3cf5b1595af72bfea8dbc837f9f6a', 'Cần thẩm định lại bản OpenCode')
    home, feed = work/'home', work/'feed'
    home.mkdir(); feed.mkdir()
    sandbox = ['/usr/bin/env','-i','/usr/bin/bwrap','--unshare-all','--die-with-parent','--new-session','--clearenv',
               '--proc','/proc','--dev','/dev','--tmpfs','/tmp']
    for p in ['/usr','/bin','/lib','/lib64','/etc/ld.so.cache','/etc/passwd','/etc/group']:
        sandbox += ['--ro-bind',p,p]
    sandbox += ['--bind',str(work),'/test','--ro-bind',str(oc),'/oc/opencode','--ro-bind',str(OLD),'/a.tar.gz',
                '--ro-bind',str(NEW),'/b.tar.gz','--setenv','HOME','/test/home','--setenv','PATH','/oc:/usr/bin:/bin',
                '--setenv','LANG','C.UTF-8','--chdir','/test','--']
    def run(*cmd):
        return subprocess.check_output([*sandbox,*cmd], timeout=100, text=True, stderr=subprocess.PIPE)
    run('tar','-xzf','/b.tar.gz')
    base = '/test/ntl-0.6.3-linux-x86_64'
    binary = base + '/ntl'
    active = '/test/home/.local/share/ntl-versions/current/ntl'
    def nt(*args, program=binary):
        return json.loads(run(program,'--json',*args))
    require(nt('update','stage','/a.tar.gz','--unsigned')['status']=='STAGED','Không stage được A')
    require(nt('update','activate','0.6.2','--yes')['current']=='0.6.2','Không dùng được A')
    require(run(active,'--version').strip()=='ntl 0.6.2','Bản A sai')
    run('ssh-keygen','-qt','ed25519','-N','','-f','/test/key')
    run('bash',base+'/scripts/ntl-release-feed.sh','/test/feed','/b.tar.gz',binary,'/test/key')
    (work/'key').unlink()
    nt('update','trust','/test/key.pub'); nt('update','feed','/test/feed')
    nt('update','auto','on')
    unit = 'ntl-fixture-'+secrets.token_hex(8)
    def scheduled():
        # The timer executes the real updater. 0.6.2 predates the tick command, so use the 0.6.3 controller.
        fifo = work/'receipt'
        os.mkfifo(fifo,0o600)
        fd = os.open(fifo,os.O_RDWR|os.O_NONBLOCK)
        try:
            subprocess.run(['systemd-run','--user','--quiet','--collect','--unit='+unit,'--on-active=2s',
                            '--timer-property=AccuracySec=100ms','--timer-property=RemainAfterElapse=no',
                            '--property=RuntimeMaxSec=180','--property=UMask=0077', *sandbox,
                            '/bin/sh','-c','exec "$1" --json update tick > /test/receipt','tick',binary],check=True,timeout=10)
            require(select.select([fd],[],[],185)[0], 'Không có biên nhận timer')
            return json.loads(os.read(fd,65536))
        finally:
            os.close(fd)
            subprocess.run(['systemctl','--user','stop',unit+'.timer',unit+'.service'],timeout=12,
                           stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
            fifo.unlink()
    start = time.monotonic()
    require(scheduled().get('status')=='SWITCHED','Timer không chuyển bản')
    duration = round(time.monotonic()-start,2)
    state = nt('update','status',program=active)
    require(state['status']=='AUTO_ACTIVE' and state['active']=='0.6.3' and state['trigger_observed'] and state['last_applied'], 'Thiếu bằng chứng kích hoạt')
    contract = nt('update','contract',program=active)
    require(contract==json.loads((feed/'stable.json').read_text())['contract'],'Sai hợp đồng bộ B')
    current = home/'.local/share/ntl-versions/current'
    require(digest(current/'ntl')==digest(work/'ntl-0.6.3-linux-x86_64/ntl'),'Sai binary')
    require(digest(current/'schema/response.v1.schema.json')==contract['schema_sha256'],'Sai schema')
    probe = nt('opencode-check',program=active)['probe']
    require(probe['trap_control'] and probe['trap_denied'] and not probe['guarded_trap_requests'] and probe['plugin_loaded'] and probe['cancel_disconnect'] and probe['models']==['ntl-web/auto','ntl-web/think'],'Guard sau cập nhật không đạt')
    require(nt('update','tick',program=active)['status']=='NOT_DUE','Không giữ lịch')
    require(nt('update','rollback','--yes',program=active)['current']=='0.6.2' and run(active,'--version').strip()=='ntl 0.6.2','Rollback không đạt')
    return dict(result='PASS',kind='UPDATE_LOCAL_FIXTURE',trigger='systemd --user transient timer',controller='0.6.3',
                before='0.6.2',after=state['active'],rollback='0.6.2',seconds=duration,contract=contract,
                guard_trap_requests=probe['guarded_trap_requests'],positive_control=probe['trap_control'],
                models=probe['models'],source='private temporary local folder',network='loopback only',real_web_sends=0)


if __name__=='__main__':
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix='ntl-u05-') as directory:
        print(json.dumps(test(Path(directory)),indent=2))
