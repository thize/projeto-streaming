"""Rotate all profiles against one 60 Hz D3D11 source with identical phase."""
from live import trial,os,Path,json
os.environ.update(TEST_ENGINE='1',SCENE_LEAD='11',UI_PIN='1')
for test,mode,seconds,repeats in [('marker','gpui',10,3),('performance','gpui',12,3),('solo','solo',10,1)]:
    diag=test!='performance'
    os.environ['UI_DIAG']=str(int(diag))
    for group in range(repeats):
        for step in range(3):
            v=['fast','raw','raw+sdk'][(group+step)%3]
            os.environ['UI_VARIANT']=v
            out=Path('runs/engine')/test/f'{group}-{step}-{v}'
            if (out/'result.json').exists():continue
            print(out,flush=True)
            trial(mode,seconds,out)
            if diag:
                for attempt in range(2):
                    if len(json.loads((out/'result.json').read_text())['marker_ms'])>=11:break
                    out.rename(out.with_name(out.name+f'.incomplete-{attempt}'))
                    trial(mode,seconds,out)

