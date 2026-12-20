"""Run the packaged Metal player against the synthetic source, without desktop capture."""
from pathlib import Path
import os, subprocess as sp, json
root = Path(__file__).resolve().parents[1]
exe = root / 'target/Stream.app/Contents/MacOS/stream'
env = {k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env.update(STREAM_NATIVE='1', STREAM_RELIABLE='1', STREAM_SECONDS='5', STREAM_LISTEN='0')
host = sp.Popen([exe,'host','demo','127.0.0.1:0'],stdout=sp.PIPE,env=env,text=True)
try:
    address = host.stdout.readline().split()[1]
    key = host.stdout.readline()
    player = sp.run([exe,'play',address],env=env,input=key,text=True,timeout=25,stdout=sp.PIPE,check=True)
    stats = json.loads(player.stdout)
    assert host.wait(timeout=10) == 0
    assert stats['delivered'] > 0 and stats['lost'] == 0
    print(json.dumps(stats))
finally:
    if host.poll() is None:
        host.terminate()
        host.wait()
