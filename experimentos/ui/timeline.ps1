# Private instrumented capture worker. Only the benchmark's generated window.
$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/../.."
$dir='target/timeline'
New-Item -ItemType Directory -Force "$dir/windows","$dir/target/native" | Out-Null
Copy-Item target/ui-ab/target/native/*.dll "$dir/target/native"
Copy-Item target/ui-ab/target/fast.exe "$dir/target"
Copy-Item windows/build.cmd,windows/metrics.h,windows/player_input.h "$dir/windows"
Copy-Item target/ui-ab/windows/native.cpp "$dir/windows"
$env:STREAM_SDK=(Resolve-Path target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared).Path
$src=Get-Content windows/capture.cpp -Raw
$src=$src.Replace('int count=0;', 'if(strcmp(argv[1],"gfxcapture")||!getenv("UI_TIMELINE")||!limit||limit>20)return 2; FILE* clip=fopen("target/timeline/test.h264","wb"); if(!clip)return 2; int count=0;')
$src=$src.Replace('av_packet_unref(packet);','fwrite(packet->data,1,packet->size,clip); av_packet_unref(packet);')
Set-Content "$dir/windows/capture.cpp" $src -Encoding utf8
& "./$dir/windows/build.cmd"
if ($LASTEXITCODE){throw 'build failed'}
$env:UI_TIMELINE='1'
$env:UI_VARIANT='raw+trace'
$env:UI_DIAG='1'
$env:UI_PIN='1'
python -B experimentos/ui/live.py timeline 15 gpui *> runs/timeline.log
if($LASTEXITCODE){throw 'live failed'}
python -B experimentos/ui/timeline.py



