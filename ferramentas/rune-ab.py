"""Run from projeto-streaming after building the Rune example and local player."""
import json, os, re, subprocess, time, psutil, sys
from pathlib import Path
root = Path(__file__).resolve().parents[1]
os.chdir(root)
ts = Path('runs/native/h264-60.ts')
data = ts.read_bytes()
offsets = json.loads(subprocess.check_output(['ffprobe','-v','error','-show_packets','-show_entries','packet=pos','-of','json',ts]))
pos = [int(f['pos']) for f in offsets['packets']] + [len(data)]
pos[0] = 0
assert len(pos) == 181
env = {k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env.update(OVERLAY_SECONDS='7', STREAM_VSYNC='0')
def player(probe):
    exe = 'target/rune-check/target/stream.exe' if probe else 'dist/local/stream.exe'
    with subprocess.Popen([exe,'native-sink'],stdin=subprocess.PIPE,stderr=subprocess.PIPE,env=env) as p:
        start = time.perf_counter()
        for i in range(180):
            p.stdin.write(data[pos[i]:pos[i+1]])
            p.stdin.flush()
            time.sleep(max(0,start+(i+1)/60-time.perf_counter()))
        p.stdin.close()
        p.wait(10)
        log = p.stderr.read().decode(errors='replace')
        assert p.returncode == 0 and 'decoded=180' in log, log
        return [s for s in log.splitlines() if s.startswith(('misc=', 'surface=', 'decoded=', 'startup_', 'display='))]
if 'probe' in sys.argv:
    print(*player(True),sep='\n')
    sys.exit()
def trial(mode):
    rec = dict(mode=mode)
    if mode=='solo':
        rec['player']=player(False)
        return rec
    path = 'dist/local/launcher.exe' if mode=='gpui' else 'target/rune-src/target/release/examples/overlay_hud_cost.exe'
    p = subprocess.Popen([path],env=env,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
    try:
        time.sleep(2)
        proc = psutil.Process(p.pid)
        proc.cpu_percent()
        rec['player']=player(False)
        rec['cpu_one_core_pct']=proc.cpu_percent()
        rec['private_MiB']=round(proc.memory_info().private/2**20,2)
    finally:
        if mode=='gpui' and p.poll() is None:
            p.terminate()
        try:
            output=p.communicate(timeout=12)[0]
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
            raise
    if mode=='rune':
        rec['hud']=[s for s in output.decode(errors='replace').splitlines() if 'frames=' in s]
        assert p.returncode == 0 and rec['hud'],output[-800:]
    return rec
results=[]
for mode in ['solo','gpui','rune','rune','gpui','solo','gpui','solo','rune']:
    results.append(trial(mode))
    print(results[-1],flush=True)
    Path('runs/rune-ab.json').write_text(json.dumps(results,indent=2))

