import csv,json,re,subprocess as sp
from pathlib import Path
from statistics import median
folder=Path('runs/timeline/0-gpui')
host=(folder/'host.txt').read_text()
play=(folder/'play.txt').read_text()
records=json.loads((folder/'result.json').read_text())
cap={int(i):(float(a),float(b)) for i,a,b in re.findall(r'CAP (\d+) ([\d.]+) ([\d.]+)',host)}
def times(label):
    return {int(i):float(v) for i,v in re.findall(label+r' (\d+) ([\d.]+)',play)}
rx,dec,pres=map(times,['RX','DEC','PRES'])
pixels=sp.check_output(['ffmpeg','-loglevel','error','-i','target/timeline/test.h264',
    '-vf','crop=4:4:300:400,format=rgb24','-fps_mode','passthrough','-f','rawvideo','pipe:1'])
assert len(pixels)==48*len(cap)
transitions=[]
previous=False
for index in range(len(cap)):
    red,_,blue=pixels[index*48:index*48+3]
    assert abs(red-blue)>90
    if (blue>red)!=previous:
        transitions.append(index+1)
        previous=not previous
assert len(transitions)==len(records['marker_ms']) and len(transitions)>10
rows=[]
for n,t,total in zip(transitions,records['marker_start'],records['marker_ms']):
    if n not in pres: continue
    ts=[t,*cap[n],rx[n],dec[n],pres[n],t+total/1000]
    rows.append([n,*[round((b-a)*1000,4) for a,b in zip(ts,ts[1:])],total])
dest=Path('evidencias/v3')
dest.mkdir(parents=True,exist_ok=True)
with (dest/'timeline.csv').open('w',newline='') as f:
    w=csv.writer(f)
    w.writerow(['frame','source_to_capture','encode','pipes_and_quic','decode_submission','until_present_returns','after_present_to_probe','total_ms'])
    w.writerows(rows)
print(len(rows),[median(col) for col in zip(*rows)])

