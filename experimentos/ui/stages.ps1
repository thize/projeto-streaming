# Instrument a private DLL, never the distributed player.
$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/../.."
$dir='target/lat-stages'
New-Item -ItemType Directory -Force "$dir/windows","$dir/target/native" | Out-Null
Copy-Item dist/local/native/*.dll "$dir/target/native"
Copy-Item target/distribution/stream.exe "$dir/target"
Copy-Item windows/build.cmd,windows/metrics.h,windows/player_input.h "$dir/windows"
$env:STREAM_SDK=(Resolve-Path target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared).Path
$src=Get-Content windows/native.cpp -Raw
$src=$src.Replace('static void decode(Input&',@'
static double qpcSeconds(){
    LARGE_INTEGER freq,t;
    QueryPerformanceFrequency(&freq);QueryPerformanceCounter(&t);
    return double(t.QuadPart)/freq.QuadPart;
}
static void decode(Input&
'@)
$src=$src.Replace('rc=avcodec_send_packet(input.codec','if(!eof) fprintf(stderr,"PACKET %lld %.8f\n",(long long)input.packet->pts,qpcSeconds()); rc=avcodec_send_packet(input.codec')
$src=$src.Replace('box.put(f);','fprintf(stderr,"OUTPUT %lld %.8f\n",(long long)f->pts,qpcSeconds()); box.put(f);')
$src=$src.Replace('auto status=swap->Present(vsync?1:0,(!vsync&&tearing)?DXGI_PRESENT_ALLOW_TEARING:0);','double displayStart=qpcSeconds(); auto status=swap->Present(vsync?1:0,(!vsync&&tearing)?DXGI_PRESENT_ALLOW_TEARING:0); fprintf(stderr,"DISPLAY %lld %.8f %.8f\n",(long long)f->pts,displayStart,qpcSeconds());')
Set-Content "$dir/windows/native.cpp" $src -Encoding utf8
& "./$dir/windows/build.cmd"
if ($LASTEXITCODE){throw 'instrumentation failed'}
python -B experimentos/ui/stages.py
if ($LASTEXITCODE){throw 'stage test failed'}





