"""Synthetic loopback. No OS device settings or physical input are changed."""
import os, json, subprocess as sp, re
from pathlib import Path
exe=Path(os.getenv('REOPEN_DIR','target/desktop-clean'))/'stream.exe'
Path('runs/audio-diag').mkdir(parents=True,exist_ok=True)
env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env.update(STREAM_REPORT_DIR='runs/audio-diag', STREAM_NATIVE='1', STREAM_LISTEN='1', STREAM_RELIABLE='1', STREAM_SECONDS='6')
if "TEST_READY" in os.environ:env["STREAM_WAIT_VIDEO"]=os.environ["TEST_READY"]
if os.getenv("TEST_FULL")=="1":env["STREAM_FULL_PROBE"]="1"
with sp.Popen([exe,'host','demo','127.0.0.1:0'],stdout=sp.PIPE,env=env) as server:
    try:
        ip=re.match(rb'Host (127\.0\.0\.1:\d+) ',server.stdout.readline())[1].decode()
        result=sp.run([exe,'play',ip],input=server.stdout.readline(),env=env,stdout=sp.PIPE,timeout=18)
        result.check_returncode()
        assert server.wait(timeout=8)==0
        stats=json.loads(result.stdout)
        assert stats['delivered']>0 and not stats['lost']
        Path('evidencias/desktop/player-audio.json').write_text(json.dumps(stats,indent=2))
    finally:
        if server.poll() is None:server.kill()
