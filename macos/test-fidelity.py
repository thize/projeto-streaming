"""Compare Apple hardware encoders against a single synthetic SDR reference."""
import json, pathlib, re, subprocess, tempfile
root = pathlib.Path(__file__).resolve().parents[1]
def run(*args):
    p = subprocess.run(args, capture_output=True, text=True, timeout=90)
    if p.returncode:
        raise RuntimeError(p.stderr[-1200:])
    return p.stdout + p.stderr

def ff(*args):
    return run("ffmpeg","-hide_banner","-nostdin","-y",*args)

with tempfile.TemporaryDirectory() as tmp:
    d = pathlib.Path(tmp)
    card = d/"card"
    run("swiftc",root/"macos/QualityCard.swift","-o",card)
    run(card,"draw",d/"strip.png")
    ref = d/"input.y4m"
    ff("-f","lavfi","-i","testsrc2=size=1280x560:rate=30","-loop","1","-framerate","30",
       "-i",d/"strip.png","-filter_complex","[1:v]format=yuv420p[top];[top][0:v]vstack","-frames:v","90",ref)
    def ocr(path):
        frame = d/"frame.png"
        ff("-loglevel","error","-i",path,"-vf",r"select=eq(n\,45),crop=448:160:0:0,scale=896:320","-frames:v","1",frame)
        return int(run(card,"read",frame).splitlines()[0])
    report = dict(target_kbps=4000, fps=30, frames=90, size="1280x720", reference_rows=ocr(ref), results={})
    assert report["reference_rows"] == 4, report
    for codec,fmt in [("h264","nv12"),("hevc","nv12"),("hevc","p010le")]:
        key = codec + "-" + fmt
        path = d/(key+".mov")
        ff("-i",ref,"-c:v",codec+"_videotoolbox","-allow_sw","0","-realtime","1","-bf","0","-g","30",
           "-b:v","4000k","-constant_bit_rate","1","-pix_fmt",fmt,path)
        info = json.loads(run("ffprobe","-v","error","-show_streams","-of","json",path))["streams"][0]
        assert int(info["nb_frames"]) == 90 and info["codec_name"] == codec
        assert info["pix_fmt"] == ("yuv420p10le" if fmt=="p010le" else "yuv420p")
        args = ["-i",path,"-i",ref,"-filter_complex"]
        stats = ff(*args,"[0:v]format=yuv420p,setpts=PTS-STARTPTS[a];[a][1:v]psnr","-f","null","-")
        score = ff(*args,"[0:v]format=yuv420p,setpts=PTS-STARTPTS[a];[a][1:v]ssim","-f","null","-")
        psnr = {k:round(float(v),3) for k,v in re.findall(r"\b(y|u|v|average):([\d.]+)",stats)}
        assert len(psnr)==4
        report["results"][key] = dict(kbps=round(int(info["bit_rate"])/1000), profile=info["profile"],
            psnr_db=psnr,ssim=float(re.search(r"All:([\d.]+)",score)[1]), exact_rows=ocr(path))
    print(json.dumps(report,indent=2))
