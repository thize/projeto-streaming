"""Repeat the GPUI comparison with the Windows D3D11 readiness signal."""
from live import os,Path,trial,json
os.environ.update(TEST_ENGINE='1',SCENE_LEAD='11',UI_PIN='1')
for phase in ['marker','performance']:
    os.environ['UI_DIAG']=str(int(phase=='marker'))
    for i in range(3):
        for j in range(3):
            v=['fast','raw','raw+sdk+ready'][(i+j)%3]
            os.environ['UI_VARIANT']=v
            out=Path('runs/engine-ready')/phase/f'{i}-{j}-{v}'
            if (out/'result.json').exists():continue
            print(out,flush=True)
            trial('gpui',10 if phase=='marker' else 12,out)
            if phase=='marker':
                for attempt in range(2):
                    if len(json.loads((out/'result.json').read_text())['marker_ms'])>=11: break
                    out.rename(out.with_name(out.name+f'.incomplete-{attempt}'))
                    trial('gpui',10,out)

