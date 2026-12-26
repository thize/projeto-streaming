#pragma once
#include <dwmapi.h>
#pragma comment(lib,"dwmapi.lib")
#pragma comment(lib,"gdi32.lib")
#include <array>
#include <cstdint>
#include <string>

// Measurements describe CPU intervals, not GPU completion or optical latency.
struct Histogram {
    static constexpr unsigned limits[]={100,250,500,1000,2000,4000,8000,16667,33334,50000,100000};
    std::array<std::atomic<unsigned>,12> counts{};
    void add(Clock::time_point start){
        auto us=std::chrono::duration_cast<std::chrono::microseconds>(Clock::now()-start).count();
        ++counts[std::lower_bound(std::begin(limits),std::end(limits),us)-limits];
    }
    void print(const char* name){
        fprintf(stderr,"histogram=%s bins=",name);
        for(size_t i=0;i<counts.size();++i)fprintf(stderr,"%s%u",i?",":"",counts[i].load());
        fputc('\n',stderr);
    }
};
struct Metrics {
    bool overlay=getenv("STREAM_OVERLAY")&&atoi(getenv("STREAM_OVERLAY"))==1;
    bool enabled=overlay||(getenv("STREAM_METRICS")&&atoi(getenv("STREAM_METRICS"))==1);
    std::atomic<bool> visible{overlay};
    Histogram decode,queue,wait,blit,present,total;
    std::atomic<uint32_t> decodeUsEma{0};
    HWND parentHwnd=nullptr;
    HWND label=nullptr;
    HFONT font=nullptr;
    HBRUSH bgBrush=nullptr;
    unsigned videoWidth=0,videoHeight=0;
    const wchar_t* codecName=L"H.264";
    double lastFps=0,lastFrameMs=0;
    unsigned lastDrops=0;
    const char* session=getenv("STREAM_SESSION_MODE");
    const wchar_t* profile=_wgetenv(L"STREAM_PROFILE");
    bool mouse=false,relative=false,automatic=false;
    unsigned previous=0,timeouts=0,occluded=0;
    Clock::time_point last=Clock::now();
    ~Metrics(){
        if(font)DeleteObject(font);
        if(bgBrush)DeleteObject(bgBrush);
    }
    void setVideo(int codecId,unsigned w,unsigned h){
        videoWidth=w;videoHeight=h;
        codecName=codecId==AV_CODEC_ID_HEVC?L"HEVC":(codecId==AV_CODEC_ID_AV1?L"AV1":L"H.264");
    }
    void recordDecode(Clock::time_point start){
        if(enabled)decode.add(start);
        auto us=std::chrono::duration_cast<std::chrono::microseconds>(Clock::now()-start).count();
        if(us<0)us=0;
        if(us>500000)us=500000;
        uint32_t prev=decodeUsEma.load(std::memory_order_relaxed);
        uint32_t sample=static_cast<uint32_t>(us);
        decodeUsEma.store(prev?(prev*7+sample*3)/10:sample,std::memory_order_relaxed);
    }
    void ensureLabel(HWND parent){
        if(label||!parent)return;
        if(!bgBrush)bgBrush=CreateSolidBrush(RGB(11,15,23));
        if(!font)font=CreateFontW(-15,0,0,0,FW_MEDIUM,FALSE,FALSE,FALSE,DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,CLIP_DEFAULT_PRECIS,CLEARTYPE_QUALITY,FIXED_PITCH|FF_MODERN,L"Consolas");
        label=CreateWindowExW(WS_EX_TRANSPARENT,L"STATIC",L"STREAM  |  D3D11VA\r\nAguardando vídeo...",
            WS_CHILD|(visible?WS_VISIBLE:0)|SS_LEFT,
            10,10,420,130,parent,nullptr,GetModuleHandleW(nullptr),nullptr);
        if(label&&font)SendMessageW(label,WM_SETFONT,reinterpret_cast<WPARAM>(font),TRUE);
    }
    // What the mouse does now, which may differ from what the profile started with.
    std::wstring modeLine()const{
        std::wstring lines;
        if(mouse)lines=std::wstring(L"Modo    ")+(relative?L"Jogo":L"Desktop")+(automatic?L"  ·  automático\r\n":L"  ·  fixo\r\n");
        std::wstring name=profile&&*profile?profile:!session?L"":!strcmp(session,"game")?L"Jogos":
            !strcmp(session,"desktop")?L"Desktop":L"";
        // A longer name than the app allows would not fit in the text below.
        if(!name.empty())lines+=L"Perfil  "+name.substr(0,32)+L"\r\n";
        return lines;
    }
    // A still screen brings no frame, so a change of mode does not wait for the next tick.
    void setMouse(bool on,bool rel,bool follows){
        if(on==mouse&&rel==relative&&follows==automatic)return;
        mouse=on;relative=rel;automatic=follows;
        renderLabel();
    }
    void renderLabel(){
        if(!label||!visible.load(std::memory_order_relaxed))return;
        double decMs=double(decodeUsEma.load(std::memory_order_relaxed))/1000.0;
        wchar_t text[400]{};
        swprintf_s(text,
            L"STREAM  ·  %ls  ·  %ux%u  ·  D3D11VA\r\n%ls"
            L"FPS     %.1f tela  ·  Frame %.2f ms\r\n"
            L"Dec     %.2f ms  ·  Drops %u\r\n"
            L"DXGI    %u timeouts  ·  Oclusões %u\r\n"
            L"Ctrl+Alt+Shift+O alterna overlay",
            codecName,videoWidth,videoHeight,modeLine().c_str(),lastFps,lastFrameMs,decMs,lastDrops,timeouts,occluded);
        SetWindowTextW(label,text);
        InvalidateRect(label,nullptr,TRUE);
    }
    void toggle(HWND parent){
        const bool next=!visible.load(std::memory_order_relaxed);
        visible.store(next,std::memory_order_relaxed);
        if(parent)parentHwnd=parent;
        if(next)ensureLabel(parentHwnd);
        if(label){
            ShowWindow(label,next?SW_SHOWNA:SW_HIDE);
            if(next)renderLabel();
        }
    }
    LRESULT colorStatic(HDC hdc,HWND ctl){
        if(!label||ctl!=label||!bgBrush)return 0;
        SetTextColor(hdc,RGB(241,245,249));
        SetBkColor(hdc,RGB(11,15,23));
        return reinterpret_cast<LRESULT>(bgBrush);
    }
    void init(HWND parent,IDXGIAdapter* adapter){
        parentHwnd=parent;
        last=Clock::now();
        if(!enabled)return;
        DXGI_ADAPTER_DESC desc{};
        if(SUCCEEDED(adapter->GetDesc(&desc))){
            char name[512]{};
            WideCharToMultiByte(CP_UTF8,0,desc.Description,-1,name,sizeof(name),nullptr,nullptr);
            fprintf(stderr,"adapter=%s dedicated_bytes=%llu\n",name,(unsigned long long)desc.DedicatedVideoMemory);
        }
        DWM_TIMING_INFO timing{};timing.cbSize=sizeof(timing);
        LARGE_INTEGER frequency{};QueryPerformanceFrequency(&frequency);
        if(SUCCEEDED(DwmGetCompositionTimingInfo(nullptr,&timing))&&timing.qpcRefreshPeriod)
            fprintf(stderr,"dwm_hz=%.5f\n",double(frequency.QuadPart)/timing.qpcRefreshPeriod);
        if(overlay){
            ensureLabel(parent);
            if(!label)throw std::runtime_error("diagnostic overlay");
            renderLabel();
        }
    }
    void tick(unsigned frames,unsigned drops,double ms){
        const bool show=visible.load(std::memory_order_relaxed);
        if(!enabled&&!show)return;
        auto now=Clock::now();
        double elapsed=std::chrono::duration<double>(now-last).count();
        if(elapsed<1.)return;
        double fps=(frames-previous)/elapsed;last=now;previous=frames;
        lastFps=fps;lastFrameMs=ms;lastDrops=drops;
        if(enabled)fprintf(stderr,"video_tick=%u fps=%.2f drops=%u occluded=%u\n",frames,fps,drops,occluded);
        if(show&&label)renderLabel();
    }
    void report(){
        if(!enabled)return;
        fprintf(stderr,"dxgi_timeouts=%u occluded=%u overlay=%d\n",timeouts,occluded,int(label!=nullptr));
        fprintf(stderr,"upper_us=");
        for(auto x:Histogram::limits)fprintf(stderr,"%u,",x);
        fprintf(stderr,"inf\n");
        decode.print("decode");queue.print("queue");wait.print("dxgi_wait");blit.print("video_processor");
        present.print("present");total.print("ready_to_present");
    }
};
static Metrics metrics;

