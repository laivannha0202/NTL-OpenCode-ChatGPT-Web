#!/usr/bin/python3 -I
"""Xvfb + XFWM + Brave + relay.html thật, host mồi đóng mạng ngoài. Xvfb phải sẵn trong PATH."""
import ctypes as c
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import threading
from time import monotonic, sleep

app = (Path(__file__).resolve().parents[1]/'ntl-v6-2/src/relay.html').read_bytes()
page = b'''<title>NTL-L8-ONLY</title><iframe id="f" src="/card"></iframe><script>
addEventListener('message',async ({data,source})=>{
 if (source!==f.contentWindow) return;
 const reply=result=>source.postMessage({jsonrpc:'2.0',id:data.id,result},location.origin);
 if(data.method==='ui/initialize') reply({hostCapabilities:{}});
 else if(data.method==='ui/notifications/initialized') source.postMessage({jsonrpc:'2.0',method:'ui/notifications/tool-result',params:{_meta:{'ntl/card':'fixture'},structuredContent:{mode:'auto'}}},location.origin);
 else if(data.method==='tools/call' && data.params.name==='relay_next'){
   await fetch('/next/'+document.visibilityState,{method:'POST'}); reply({structuredContent:{}});
 }else if(data.method==='ui/message') await fetch('/unexpected',{method:'POST'});
});</script>'''
records=[]
changed=threading.Condition()


class Handler(BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_GET(self):
        data={'/':page,'/card':app}.get(self.path)
        if not data:
            return self.send_error(404)
        self.send_response(200); self.send_header('Content-Type','text/html'); self.end_headers(); self.wfile.write(data)
    def do_POST(self):
        with changed:
            records.append((monotonic(),self.path))
            changed.notify_all()
        sleep(2)  # Model the documented idle relay_next long poll, not a synthetic GPT message.
        self.send_response(204); self.end_headers()


def output(*cmd):
    return sp.check_output(cmd,text=True,timeout=6,stderr=sp.DEVNULL)


def until(predicate,seconds=15):
    deadline=monotonic()+seconds
    while monotonic()<deadline:
        if result:=predicate(): return result
        sleep(0.15)
    raise RuntimeError(predicate.__name__)


def measure():
    from contextlib import ExitStack
    with ExitStack() as stack:
        def start(*cmd,**kw):
            p=sp.Popen(cmd,**kw)
            def close():
                if p.poll() is None:
                    p.terminate()
                    try: p.wait(timeout=6)
                    except sp.TimeoutExpired: p.kill(); p.wait()
            stack.callback(close)
            return p
        server=ThreadingHTTPServer(('127.0.0.1',0),Handler)
        stack.callback(server.server_close)
        threading.Thread(target=server.serve_forever,daemon=True).start()
        x=start('Xvfb','-displayfd','1','-screen','0','1280x960x24','-nolisten','tcp',stdout=sp.PIPE)
        os.environ['DISPLAY']=':'+str(int(x.stdout.readline()))
        start('xfwm4','--compositor=off',stdout=sp.DEVNULL)
        def wm():
            return sp.run(['wmctrl','-m'],capture_output=True).returncode==0
        until(wm)
        brave=shutil.which('brave-browser')
        version=output(brave,'--version').strip()
        start(brave,'--user-data-dir='+str(Path.home()/'isolated'),'--no-first-run','--no-default-browser-check','--disable-gpu','--disable-background-networking','--window-size=920,650',f'--app=http://127.0.0.1:{server.server_port}/',stdout=sp.DEVNULL)
        def window():
            listing=sp.run(['wmctrl','-l'],capture_output=True,text=True,timeout=6)
            return next((row.split()[0] for row in listing.stdout.splitlines() if 'NTL-L8-ONLY' in row),None)
        win=until(window,35)
        def next_visible():
            with changed:
                return changed.wait_for(lambda: records and records[-1][1]=='/next/visible',timeout=20)
        assert next_visible()
        lib=c.CDLL('libX11.so.6'); lib.XOpenDisplay.restype=c.c_void_p
        d=c.c_void_p(lib.XOpenDisplay(None)); assert d
        root=lib.XDefaultRootWindow(d)
        cover=lib.XCreateSimpleWindow(d,root,0,0,1280,960,0,0,0)
        lib.XMapRaised(d,cover); lib.XFlush(d)
        cover_id=hex(cover)
        def covered():
            order=output('xprop','-root','_NET_CLIENT_LIST_STACKING').replace(',','').split()
            return order[-1]==cover_id and hex(int(win,16)) in order and 'IsViewable' in output('xwininfo','-id',win)
        until(covered)
        output('wmctrl','-ir',cover_id,'-b','add,fullscreen,above')
        def full():
            geometry=output('xwininfo','-id',cover_id,'-stats')
            return covered() and 'Width: 1280' in geometry and 'Height: 960' in geometry and '+0+0' in geometry
        until(full)
        result=dict(kind='REAL_BRAVE_MOCK_HOST',browser=version,relay_sha256=sha256(app).hexdigest(),display='Xvfb + xfwm4',web_sends=0)
        def phase(name,state):
            began=monotonic(); count=0
            while monotonic()-began<665:
                assert state(),name
                count+=1
                threading.Event().wait(min(15,665-(monotonic()-began)))
            assert state()
            end=monotonic()
            observations=[r for r in records if began<=r[0]<=end]
            stamps=[began]+[t for t,_ in observations]+[end]
            result[name]=dict(seconds=round(end-began,2),window_checks=count+1,calls=len(observations),hidden=sum(p=='/next/hidden' for _,p in observations),max_gap_s=round(max(b-a for a,b in zip(stamps,stamps[1:])),2))
            assert observations and all(p.startswith('/next/') for _,p in observations)
        phase('covered',full)
        lib.XDestroyWindow(d,cover); lib.XSync(d,0)
        assert lib.XIconifyWindow(d,int(win,16),0); lib.XFlush(d)
        def minimized():
            return 'Iconic' in output('xprop','-id',win,'WM_STATE') and 'IsViewable' not in output('xwininfo','-id',win)
        until(minimized)
        phase('minimized',minimized)
        assert result['minimized']['hidden']
        start_restore=monotonic()
        output('wmctrl','-ia',win)
        assert next_visible() and records[-1][0]>=start_restore
        result['restore_to_poll_s']=round(records[-1][0]-start_restore,3)
        assert all(p!='/unexpected' for _,p in records)
        return result


if __name__=='__main__':
    if len(sys.argv)==1:
        with tempfile.TemporaryDirectory(prefix='ntl-l8-') as home:
            proc=sp.run(['bwrap','--unshare-net','--unshare-pid','--die-with-parent','--dev-bind','/','/','--proc','/proc','--chdir',home,'--','dbus-run-session','--',sys.executable,'-I',str(Path(__file__).resolve()),'inner'],env={'HOME':home,'LANG':'C.UTF-8','PATH':os.environ['PATH'],'XDG_RUNTIME_DIR':home},timeout=1470)
            sys.exit(proc.returncode)
    if sys.argv[1:]!=['inner'] or Path('/proc/net/dev').read_text().count(':')!=1:
        raise SystemExit('Cần môi trường cô lập mạng')
    print(json.dumps(measure(),indent=2))
