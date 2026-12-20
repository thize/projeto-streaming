"""Leave native display modes alone. Probe short synthetic fixtures and optional screen capture via pipes."""
from pathlib import Path
import json, os, subprocess as sp, time, sys
root=Path(__file__).resolve().parents[1]
binaries=root/"target/Stream.app/Contents/MacOS"
out=root/"runs/mac"
out.mkdir(parents=True,exist_ok=True)
env={k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
def probe(command,codec,extra,timeout):
    start=time.monotonic()
    producer=sp.Popen(command,stdout=sp.PIPE,stderr=sp.PIPE,env={**env,**extra})
    try:
        result=sp.run(["ffprobe","-loglevel","error","-f",codec,"-count_frames","-show_entries",
            "stream=width,height,profile,pix_fmt,codec_name,color_transfer,color_primaries,color_space,nb_read_frames","-of","json","pipe:0"],
            stdin=producer.stdout,stdout=sp.PIPE,stderr=sp.PIPE,timeout=timeout)
        producer.stdout.close()
        code=producer.wait(timeout=4)
        streams=json.loads(result.stdout or b"{}").get("streams",[])
        item=streams[0] if streams else {}
        item["ok"]=code==0 and result.returncode==0 and int(item.get("nb_read_frames",0))>0
        item["elapsed"]=round(time.monotonic()-start,3)
        return item
    finally:
        if producer.poll() is None: producer.kill();producer.wait()
results={}
if "--capture" in sys.argv:
    for codec,ten,hdr in [("h264",0,0),("hevc",0,0),("hevc",1,0),("hevc",1,1)]:
        opts=dict(STREAM_LIMIT="3",STREAM_MAX_HEIGHT="720",STREAM_MAC_CODEC=codec,STREAM_MAC_TEN=str(ten),STREAM_MAC_HDR=str(hdr))
        result=probe([binaries/"screen-host","0","30","6000"],codec,opts,14)
        key=f"screen-{codec}-ten{ten}-hdr{hdr}"
        results[key]=result
        print(key,result,flush=True)
for name,w,h,fps,frames,fmt in [
        ("4K",3840,2160,60,60,"p010le"),("8K",7680,4320,30,12,"p010le"),
        ("240fps",1280,720,240,240,"nv12"),("444",1280,720,60,30,"yuv444p")]:
    command=["ffmpeg","-v","error","-nostdin","-f","lavfi","-i",f"testsrc2=size={w}x{h}:rate={fps}",
        "-frames:v",str(frames),"-vf",f"format={fmt}","-c:v","hevc_videotoolbox","-allow_sw","0","-realtime","1","-bf","0",
        "-b:v","16000k","-f","hevc","pipe:1"]
    result=probe(command,"hevc",{},40)
    result["requested_frames"]=frames
    result["requested_fps"]=fps
    result["requested_format"]=fmt
    result["matches"]=result["ok"] and int(result["nb_read_frames"])==frames and (name!="444" or "444" in result["pix_fmt"])
    results[name]=result
    print(name,result,flush=True)
(out/"codecs.json").write_text(json.dumps(results,indent=2))
