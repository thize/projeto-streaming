$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/../.."
$dir='target/ui-ab'
New-Item -ItemType Directory -Force "$dir/windows","$dir/target/native" | Out-Null
Copy-Item dist/local/native/*.dll "$dir/target/native"
Copy-Item dist/local/stream.exe "$dir/target"
Copy-Item windows/build.cmd,windows/metrics.h,windows/player_input.h,windows/extra_input.h "$dir/windows"
Copy-Item windows/capture.cpp,windows/nv12.h,windows/curtain.h,windows/engine_pipe.h,windows/scene.cpp,windows/engine_nvenc.h "$dir/windows"
Copy-Item windows/sdk "$dir/windows" -Recurse -Force
$env:STREAM_SDK=(Resolve-Path target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared).Path
$src=Get-Content windows/native.cpp -Raw
$code=@'
HWND parent=nullptr;
        if(auto value=getenv("AB_PARENT")){
            parent=(HWND)_strtoui64(value,nullptr,10);
            DWORD pid=0;
            GetWindowThreadProcessId(parent,&pid);
            if(!pid || pid!=strtoul(getenv("AB_PID"),nullptr,10))throw std::runtime_error("parent");
            RECT r{};GetClientRect(parent,&r);
            int bar=MulDiv(48,GetDpiForWindow(parent),96);
            int w=std::min<int>(r.right,(r.bottom-bar)*16/9);
            int h=w*9/16;
            hwnd=CreateWindowW(wc.lpszClassName,L"Stream AB video",WS_CHILD|WS_CLIPSIBLINGS,(r.right-w)/2,bar,w,h,parent,nullptr,wc.hInstance,nullptr);
            if(!hwnd || GetParent(hwnd)!=parent)throw std::runtime_error("embed");
            fprintf(stderr,"embedded=%dx%d bar=%d\n",w,h,bar);
        } else hwnd=CreateWindowW(
'@
if(!$src.Contains('hwnd=CreateWindowW(') -or !$src.Contains('if(delay)Sleep(delay);')){throw 'native.cpp changed'}
$src=$src.Replace('hwnd=CreateWindowW(',$code).Replace('if(delay)Sleep(delay);','fprintf(stderr,"AB %u %.6f %.6f\n",shown,duration,std::chrono::duration<double>(Clock::now().time_since_epoch()).count()); if(delay)Sleep(delay);')
$src=$src.Replace('avcheck(avformat_find_stream_info', 'if(!mkv && getenv("AB_NOPARSE"))file->flags|=AVFMT_FLAG_NOPARSE|AVFMT_FLAG_NOFILLIN; avcheck(avformat_find_stream_info')
Set-Content "$dir/windows/native.cpp" $src -Encoding utf8
& "./$dir/windows/build.cmd"
if ($LASTEXITCODE){throw 'build failed'}




