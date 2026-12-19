from live import os,Path,trial
os.environ.update(TEST_ENGINE='1',SCENE_LEAD='11',UI_PIN='1')
for phase in ['marker','performance']:
    os.environ['UI_DIAG']=str(int(phase=='marker'))
    for i,variant in enumerate(['async','sync','sync','async']):
        os.environ['UI_VARIANT']='raw+sdk+ready'+('+async' if variant=='async' else '')
        out=Path('runs/async')/phase/f'{i}-{variant}'
        if os.getenv("RESUME_ASYNC") and (out/"result.json").exists():continue
        print(out,flush=True)
        trial('gpui',10 if phase=='marker' else 12,out)


