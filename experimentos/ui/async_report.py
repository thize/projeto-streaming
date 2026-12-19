"""Compare only comparable runs. Invalid surfaces abort analysis."""
import json
import engine_report as er

dest=er.root/'evidencias/async'
dest.mkdir(exist_ok=True,parents=True)
summary={}
trials={}
for mode in ['async','sync']:
    phases={}
    for phase in ['marker','performance']:
        rows=[]
        for path in sorted((er.root/'runs/async'/phase).glob('*-'+mode+'/result.json')):
            r=er.load(path)
            scene=(path.parent/'scene.txt').read_text()
            assert ('async_nvenc=1' in scene)==(mode=='async')
            assert ('+async' in r['variant'])==(mode=='async')
            r['encoder_busy']=scene.count('encoder_busy=')
            if phase=='marker':assert r['marker_ms']
            rows.append(r)
        assert len(rows)==2
        phases[phase]=rows
    s=er.summarize(phases)
    # Two runs cannot support a useful startup p95. Keep both raw values.
    s['first_ms']=[r['startup_ms'] for r in phases['performance']]
    s['encoder_busy']=sum(r['encoder_busy'] for r in phases['performance'])
    summary[mode]=s
    trials[mode]=phases
    print(mode,s)
for name,data in [('summary',summary),('trials',trials)]:
    (dest/(name+'.json')).write_text(json.dumps(data,indent=2))


