"""Alternate control and candidate, with a separate diagnostic series."""
import os
import json
from pathlib import Path
from live import trial

def run():
    v3=os.environ.get('UI_V3')=='1'
    if v3: os.environ['UI_PIN']='1'
    for diag,seconds,modes in [
        (1,10,'solo gpui rune rune gpui solo'),
        (0,12,'solo rune gpui gpui solo rune rune gpui solo gpui rune rune gpui'),
    ]:
        os.environ['UI_DIAG']=str(diag)
        for i,mode in enumerate(modes.split()):
            order=['fast','raw'] if v3 else ['base','fast']
            if i%2==0: order.reverse()
            for profile in order:
                os.environ['UI_VARIANT']=profile
                out=Path('runs/v3' if v3 else 'runs/latency')/('diagnostic' if diag else 'main')/f'{i:02}-{mode}-{profile}'
                if (out/'result.json').exists(): continue
                print(out,flush=True)
                trial(mode,seconds,out)
                if v3 and diag:
                    for attempt in range(2):
                        if len(json.loads((out/'result.json').read_text())['marker_ms'])>=12: break
                        out.rename(out.with_name(out.name+f'.incomplete-{attempt}'))
                        trial(mode,seconds,out)
if __name__=='__main__':
    run()

