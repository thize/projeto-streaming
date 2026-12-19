"""Exercise only the 520x100 preview. No mode switch, desktop readback or hotkey."""
import ctypes as ct, subprocess as sp, json, os, time
from ctypes import wintypes as wt
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[1])
u=ct.windll.user32
u.SetProcessDpiAwarenessContext(ct.c_void_p(-4))
u.FindWindowW.restype=wt.HWND
base=Path(os.getenv('M4_DIR','target/native'))
report={}
for action in ['close','eof']:
    with sp.Popen([base/'capture.exe','--cover','--preview'],stdin=sp.PIPE,stdout=sp.PIPE) as child:
        try:
            assert child.stdout.readline().strip()==b'READY'
            hwnd=wt.HWND(u.FindWindowW('StreamPrivacyCover','Stream'))
            pid=wt.DWORD()
            u.GetWindowThreadProcessId(hwnd,ct.byref(pid))
            assert pid.value==child.pid
            r=wt.RECT()
            assert u.GetWindowRect(hwnd,ct.byref(r)) and (r.right-r.left,r.bottom-r.top)==(520,100)
            start=time.monotonic()
            if action=='close':assert u.PostMessageW(hwnd,0x10,0,0)
            else:child.stdin.close()
            assert child.wait(timeout=3)==0
            report[action+'_ms']=round((time.monotonic()-start)*1000,1)
        finally:
            if child.poll() is None:child.kill()
print(report)
Path('evidencias/m4/preview.json').write_text(json.dumps(report,indent=2))
