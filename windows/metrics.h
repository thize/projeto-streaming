#pragma once
#include <dwmapi.h>
#pragma comment(lib,"dwmapi.lib")
#include <array>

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
    Histogram decode,queue,wait,blit,present,total;
    HWND label=nullptr;
    unsigned previous=0,timeouts=0,occluded=0;
    Clock::time_point last=Clock::now();
    void init(HWND parent,IDXGIAdapter* adapter){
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
            label=CreateWindowExW(WS_EX_TRANSPARENT,L"STATIC",L"Stream | D3D11VA",WS_CHILD|WS_VISIBLE|SS_CENTER|SS_CENTERIMAGE,
                8,8,540,28,parent,nullptr,GetModuleHandleW(nullptr),nullptr);
            if(!label)throw std::runtime_error("diagnostic overlay");
        }
        last=Clock::now();
    }
    void tick(unsigned frames,unsigned drops,double ms){
        if(!enabled)return;
        auto now=Clock::now();
        double elapsed=std::chrono::duration<double>(now-last).count();
        if(elapsed<1.)return;
        double fps=(frames-previous)/elapsed;last=now;previous=frames;
        fprintf(stderr,"video_tick=%u fps=%.2f drops=%u occluded=%u\n",frames,fps,drops,occluded);
        if(label){
            wchar_t line[160]{};
            swprintf_s(line,L"D3D11VA   |   %.1f FPS   |   %.2f ms   |   Drops %u   |   DXGI %u",fps,ms,drops,timeouts);
            SetWindowTextW(label,line);
            InvalidateRect(label,nullptr,TRUE);
        }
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

