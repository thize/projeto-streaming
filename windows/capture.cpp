// Child process for the Windows host. No pixel readback or container.
#define NOMINMAX
#include "engine_pipe.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <chrono>
#include <cmath>
#include <algorithm>
#include <vector>
#include <dxgi1_2.h>
#include <dxgi1_5.h>
#include <d3d11_4.h>
#include <d3dcompiler.h>
#include <libavutil/pixfmt.h>
#include <io.h>
#include <fcntl.h>
extern "C" {
#include <libavfilter/avfilter.h>
#include <libavutil/hwcontext.h>
#include <libavfilter/buffersink.h>
#include <libavcodec/avcodec.h>
#include <libavutil/opt.h>
}
static void check(int r,const char* op){
    if(r>=0)return;
    char msg[256];av_strerror(r,msg,sizeof msg);
    fprintf(stderr,"%s: %s\n",op,msg);exit(2);
}
#include "capture_pace.h"
#include "capture_route.h"
#include "nv12.h"
#include "nvenc_native.h"
#include "curtain.h"
#include "quiet.h"
#include "pointer_hold.h"
#include "host_traits.h"
#include "gpu_power.h"
#include <mmsystem.h>
#pragma comment(lib,"gdi32.lib")
#pragma comment(lib,"dxgi.lib")
#pragma comment(lib,"d3d11.lib")
#pragma comment(lib,"d3dcompiler.lib")
#pragma comment(lib,"winmm.lib")
using Microsoft::WRL::ComPtr;

static bool matchesMonitorIdentity(const wchar_t* name,const wchar_t* identity){
    if(!name||!identity||!*name||!*identity)return false;
    if(!_wcsnicmp(identity,L"adapter:",8)){
        for(DWORD i=0;i<64;++i){
            DISPLAY_DEVICEW dev{};dev.cb=sizeof dev;
            if(!EnumDisplayDevicesW(nullptr,i,&dev,0))break;
            if(!(dev.StateFlags&DISPLAY_DEVICE_ATTACHED_TO_DESKTOP))continue;
            if(_wcsicmp(dev.DeviceName,name))continue;
            wchar_t actual[512]{};
            if(dev.DeviceID[0]||dev.DeviceString[0]){
                swprintf_s(actual,L"adapter:%ls|%ls",dev.DeviceID,dev.DeviceString);
            }else{
                swprintf_s(actual,L"adapter:%ls",dev.DeviceName);
            }
            return !_wcsicmp(actual,identity);
        }
        return false;
    }
    DISPLAY_DEVICEW monitor{};monitor.cb=sizeof monitor;
    return EnumDisplayDevicesW(name,0,&monitor,EDD_GET_DEVICE_INTERFACE_NAME)&&
           !_wcsicmp(monitor.DeviceID,identity);
}

static int adapterLuid(){
    ComPtr<IDXGIFactory1> factory;
    ComPtr<IDXGIAdapter1> adapter;
    DXGI_ADAPTER_DESC1 desc{};
    if(FAILED(CreateDXGIFactory1(IID_PPV_ARGS(&factory)))||
       FAILED(factory->EnumAdapters1(0,&adapter))||
       FAILED(adapter->GetDesc1(&desc)))return 9;
    printf("%ld %lu\n",long(desc.AdapterLuid.HighPart),(unsigned long)(desc.AdapterLuid.LowPart));
    return 0;
}

struct ResolvedDxgiOutput {
    UINT adapterIdx=0;
    UINT localOutputIdx=0;
    DXGI_OUTPUT_DESC desc{};
};

static bool findGlobalOutput(UINT targetGlobalIdx,ResolvedDxgiOutput& out){
    ComPtr<IDXGIFactory1> factory;
    if(FAILED(CreateDXGIFactory1(IID_PPV_ARGS(&factory))))return false;
    UINT globalIdx=0;
    for(UINT ai=0;ai<16;++ai){
        ComPtr<IDXGIAdapter1> adapter;
        HRESULT ahr=factory->EnumAdapters1(ai,&adapter);
        if(ahr==DXGI_ERROR_NOT_FOUND)break;
        if(FAILED(ahr))continue;
        DXGI_ADAPTER_DESC1 adesc{};
        if(SUCCEEDED(adapter->GetDesc1(&adesc))&&(adesc.Flags&DXGI_ADAPTER_FLAG_SOFTWARE))continue;
        for(UINT oi=0;oi<32;++oi){
            ComPtr<IDXGIOutput> output;
            HRESULT ohr=adapter->EnumOutputs(oi,&output);
            if(ohr==DXGI_ERROR_NOT_FOUND)break;
            if(FAILED(ohr))continue;
            DXGI_OUTPUT_DESC odesc{};
            if(FAILED(output->GetDesc(&odesc))||!odesc.AttachedToDesktop)continue;
            if(globalIdx==targetGlobalIdx){
                out.adapterIdx=ai;
                out.localOutputIdx=oi;
                out.desc=odesc;
                return true;
            }
            ++globalIdx;
            if(globalIdx>=32)return false;
        }
    }
    return false;
}

// Enumerate outputs across all hardware DXGI adapters (supports Optimus/iGPU+dGPU).
// Never assume GDI display order is DXGI order.
static int outputs(CaptureRoute* route=nullptr,const wchar_t* name=nullptr,const wchar_t* identity=nullptr){
    ComPtr<IDXGIFactory1> factory;
    if(FAILED(CreateDXGIFactory1(IID_PPV_ARGS(&factory))))return 9;
    UINT globalIdx=0;
    for(UINT ai=0;ai<16&&globalIdx<32;++ai){
        ComPtr<IDXGIAdapter1> adapter;
        HRESULT ahr=factory->EnumAdapters1(ai,&adapter);
        if(ahr==DXGI_ERROR_NOT_FOUND)break;
        if(FAILED(ahr))continue;
        DXGI_ADAPTER_DESC1 adesc{};
        if(SUCCEEDED(adapter->GetDesc1(&adesc))&&(adesc.Flags&DXGI_ADAPTER_FLAG_SOFTWARE))continue;
        for(UINT oi=0;oi<32&&globalIdx<32;++oi){
            ComPtr<IDXGIOutput> output;
            HRESULT hr=adapter->EnumOutputs(oi,&output);
            if(hr==DXGI_ERROR_NOT_FOUND)break;
            DXGI_OUTPUT_DESC desc{};
            if(FAILED(hr)||FAILED(output->GetDesc(&desc)))continue;
            if(!desc.AttachedToDesktop)continue;
            const UINT slot=globalIdx++;
            if(!route){printf("%u %ls\n",slot,desc.DeviceName);continue;}
            if(_wcsicmp(desc.DeviceName,name))continue;
            bool same=matchesMonitorIdentity(name,identity);
            route->consider(slot,true,true,same);
        }
    }
    return 0;
}
static bool correctDisplayDevice(ID3D11Device* d3dDevice,UINT index,const wchar_t* name,const wchar_t* identity){
    ComPtr<IDXGIDevice> device;
    ComPtr<IDXGIAdapter> adapter;
    ComPtr<IDXGIOutput> output;
    DXGI_OUTPUT_DESC desc{};
    return SUCCEEDED(d3dDevice->QueryInterface(IID_PPV_ARGS(&device)))&&
        SUCCEEDED(device->GetAdapter(&adapter))&&SUCCEEDED(adapter->EnumOutputs(index,&output))&&
        SUCCEEDED(output->GetDesc(&desc))&&desc.AttachedToDesktop&&
        !_wcsicmp(desc.DeviceName,name)&&matchesMonitorIdentity(name,identity);
}
static bool correctDisplay(AVFrame* frame,UINT index,const wchar_t* name,const wchar_t* identity){
    auto hw=(AVHWFramesContext*)frame->hw_frames_ctx->data;
    auto ctx=(AVD3D11VADeviceContext*)hw->device_ctx->hwctx;
    return correctDisplayDevice(ctx->device,index,name,identity);
}
static void setGpuRealtimePriority(ID3D11Device* d3dDevice){
    ComPtr<IDXGIDevice> dxgi;
    if(SUCCEEDED(d3dDevice->QueryInterface(IID_PPV_ARGS(&dxgi)))){
        dxgi->SetGPUThreadPriority(7);
    }
}
// Scheduling class of the whole process, so a heavy game does not starve capture and encode.
// HIGH only: REALTIME can freeze the desktop.
static void raiseGpuSchedulingPriority(){
    const char* wanted=getenv("STREAM_GPU_PRIORITY");
    if(wanted&&!strcmp(wanted,"normal")){fprintf(stderr,"gpu_priority=normal reason=disabled\n");return;}
    using SetClass=LONG(WINAPI*)(HANDLE,int);
    constexpr int kHigh=4; // D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH
    HMODULE gdi=LoadLibraryW(L"gdi32.dll");
    auto set=gdi?reinterpret_cast<SetClass>(reinterpret_cast<void*>(
        GetProcAddress(gdi,"D3DKMTSetProcessSchedulingPriorityClass"))):nullptr;
    if(!set){fprintf(stderr,"gpu_priority=normal reason=unavailable\n");return;}
    const LONG status=set(GetCurrentProcess(),kHigh);
    fprintf(stderr,"gpu_priority=%s status=%08lx\n",status>=0?"high":"normal",static_cast<unsigned long>(status));
}
static void computeTargetSize(int srcW,int srcH,int& outW,int& outH){
    outW=srcW&~1;outH=srcH&~1;
    int maxW=0,maxH=0;
    if(auto v=getenv("STREAM_MAX_WIDTH")){int n=atoi(v);if(n>=640&&n<=7680)maxW=n;}
    if(auto v=getenv("STREAM_MAX_HEIGHT")){int n=atoi(v);if(n>=360&&n<=4320)maxH=n;}
    double scale=1.0;
    if(maxW>0&&outW>maxW)scale=std::min(scale,double(maxW)/double(outW));
    if(maxH>0&&outH>maxH)scale=std::min(scale,double(maxH)/double(outH));
    if(scale<1.0){
        outW=std::max(2,int(double(outW)*scale)&~1);
        outH=std::max(2,int(double(outH)*scale)&~1);
    }
}
static void setOptIfSupported(AVCodecContext* c,AVDictionary** opts,const char* key,const char* val){
    if(av_opt_find(c->priv_data,key,nullptr,0,AV_OPT_SEARCH_CHILDREN)){
        av_dict_set(opts,key,val,0);
    }
}
static AVCodecContext* openNvencEncoder(const AVCodec* encoder,const char* encName,AVBufferRef* hwFramesCtx,
                                        int width,int height,int fps,int rate,bool convert,bool tenBit,bool headerWritten=false){
    AVCodecContext* c=avcodec_alloc_context3(encoder);
    if(!c)exit(2);
    auto hw=(AVHWFramesContext*)hwFramesCtx->data;
    if(convert&&(!hw||(tenBit?(hw->sw_format!=AV_PIX_FMT_P010LE):(hw->sw_format!=AV_PIX_FMT_NV12))))exit(3);
    c->hw_frames_ctx=av_buffer_ref(hwFramesCtx);
    if(!c->hw_frames_ctx)exit(2);
    c->width=width;c->height=height;
    c->pix_fmt=AV_PIX_FMT_D3D11;
    if(convert){c->colorspace=AVCOL_SPC_BT709;c->color_range=AVCOL_RANGE_MPEG;}
    c->time_base={1,fps};c->framerate={fps,1};
    c->bit_rate=int64_t(rate)*1000;
    c->rc_max_rate=c->bit_rate;
    c->rc_buffer_size=std::max<int64_t>(int64_t(rate)*1500/fps,65536);
    c->gop_size=fps*5;
    c->max_b_frames=0;
    AVDictionary* opts=nullptr;
    setOptIfSupported(c,&opts,"preset","p1");
    setOptIfSupported(c,&opts,"tune","ull");
    setOptIfSupported(c,&opts,"rc","vbr");
    setOptIfSupported(c,&opts,"zerolatency","1");
    setOptIfSupported(c,&opts,"delay","0");
    setOptIfSupported(c,&opts,"surfaces","4");
    setOptIfSupported(c,&opts,"rc-lookahead","0");
    setOptIfSupported(c,&opts,"forced-idr","1");
    setOptIfSupported(c,&opts,"multipass","disabled");
    setOptIfSupported(c,&opts,"spatial-aq","0");
    setOptIfSupported(c,&opts,"temporal-aq","0");
    setOptIfSupported(c,&opts,"no-scenecut","1");
    const int opened=avcodec_open2(c,encoder,&opts);
    // The codec byte is already out; a stream cannot switch codecs, so the host has to reopen it.
    if(opened<0&&headerWritten)fprintf(stderr,"direct_dxgi=fallback_abort reason=%s_unavailable_after_header\n",encName);
    check(opened,"encoder");
    if(av_dict_count(opts)){
        AVDictionaryEntry* e=nullptr;
        while((e=av_dict_get(opts,"",e,AV_DICT_IGNORE_SUFFIX)))
            fprintf(stderr,"unused_nvenc_opt=%s=%s\n",e->key,e->value);
        av_dict_free(&opts);
        exit(4);
    }
    fprintf(stderr,"RAW1 %s %dx%d preset=p1 rc=vbr gop=%d ten=%d\n",encName,c->width,c->height,c->gop_size,int(tenBit));
    return c;
}

struct RfiParser {
    int state=0; // 0 idle, 1 reading first, 2 reading last
    uint32_t first=0,last=0;
    bool hasRfi=false;
    uint32_t outFirst=0,outLast=0;
    bool feed(char ch){
        if(state==0){
            if(ch=='V'){state=1;first=0;last=0;return true;}
            return false;
        }
        if(state==1){
            if(ch>='0'&&ch<='9'){first=first*10+uint32_t(ch-'0');return true;}
            if(ch==':'){state=2;last=0;return true;}
            state=0;return false;
        }
        if(state==2){
            if(ch>='0'&&ch<='9'){last=last*10+uint32_t(ch-'0');return true;}
            if(ch=='\n'){
                if(last>=first){hasRfi=true;outFirst=first;outLast=last;}
                state=0;return true;
            }
            state=0;return false;
        }
        return false;
    }
};

static bool parentPipeClosed(HANDLE control,bool commands){
    if(!commands)return false;
    DWORD queued=0;
    if(PeekNamedPipe(control,nullptr,0,nullptr,&queued,nullptr))return false;
    DWORD err=GetLastError();
    return err==ERROR_BROKEN_PIPE||err==ERROR_INVALID_HANDLE;
}

static void pollStdinCommands(HANDLE control,bool commands,int& rate,int& digits,int& pendingRate,bool& force,bool& recover,bool canRecover,
                              bool cursorSyncEnabled,bool& pendingCursor,bool& localCursorActive,bool& cursorModeChanged,
                              RfiParser* rfi=nullptr){
    DWORD queued=0;
    if(commands&&PeekNamedPipe(control,nullptr,0,nullptr,&queued,nullptr)&&queued){
        char cmd[64];DWORD size=0;
        if(ReadFile(control,cmd,std::min<DWORD>(queued,sizeof(cmd)),&size,nullptr)){
            int requested=rate;
            for(DWORD j=0;j<size;++j){
                const char ch=cmd[j];
                if(rfi&&rfi->feed(ch))continue;
                if(cursorSyncEnabled&&pendingCursor){
                    pendingCursor=false;
                    if(ch=='0'){if(!localCursorActive){localCursorActive=true;cursorModeChanged=true;}continue;}
                    if(ch=='1'){if(localCursorActive){localCursorActive=false;cursorModeChanged=true;}continue;}
                }
                if(cursorSyncEnabled&&ch=='C'){pendingCursor=true;digits=-1;continue;}
                if(ch=='B'){digits=0;pendingRate=0;continue;}
                if(digits>=0&&digits<6&&ch>='0'&&ch<='9'){
                    pendingRate=pendingRate*10+ch-'0';++digits;continue;
                }
                if(ch=='\n'&&digits==6&&pendingRate>=500&&pendingRate<=500000)
                    requested=pendingRate;
                // Without reference invalidation (ddagrab), a lost frame is repaired by a keyframe.
                if(ch=='I'||(ch=='V'&&!rfi))force=true;
                if(ch=='R'&&canRecover)recover=true;
                digits=-1;
            }
            rate=requested;
        }
    }
}

// The FFmpeg encoder answers a bitrate change with a keyframe, so it takes one every 2 s at most.
// The native one changes in place.
struct RatePace {
    int applied=0;
    double last=-10;
    void opened(int rate){applied=rate;}
    bool due(int wanted,double at,bool native){
        if(wanted==applied||(!native&&at-last<2.0))return false;
        applied=wanted;last=at;
        return true;
    }
};

static constexpr uint32_t CURSOR_SENTINEL=0xFFFFFFFEu;

struct CursorSyncEmitter {
    bool lastSentValid=false;
    bool lastSentVisible=false;
    uint64_t lastSentHash=0;
    uint64_t cache[16]={};
    size_t cacheNext=0;
    size_t cacheCount=0;

    void resetCache(){
        lastSentValid=false;
        lastSentVisible=false;
        lastSentHash=0;
        cacheNext=0;
        cacheCount=0;
    }

    bool inCache(uint64_t h) const{
        for(size_t i=0;i<cacheCount;++i){
            if(cache[i]==h)return true;
        }
        return false;
    }

    void rememberHash(uint64_t h){
        cache[cacheNext]=h;
        cacheNext=(cacheNext+1)%16;
        if(cacheCount<16)++cacheCount;
    }

    static void putU16Le(std::vector<uint8_t>& out,uint16_t v){
        out.push_back(uint8_t(v&0xff));
        out.push_back(uint8_t((v>>8)&0xff));
    }

    static void putU64Le(std::vector<uint8_t>& out,uint64_t v){
        for(int i=0;i<8;++i)out.push_back(uint8_t((v>>(i*8))&0xff));
    }

    static uint64_t fnv1a64(const void* data,size_t len,uint64_t h=14695981039346656037ULL){
        const uint8_t* p=static_cast<const uint8_t*>(data);
        for(size_t i=0;i<len;++i){
            h^=uint64_t(p[i]);
            h*=1099511628211ULL;
        }
        return h;
    }

    static void emitRaw(const uint8_t* msg,uint32_t len){
        const uint32_t sentinel=CURSOR_SENTINEL;
        if(fwrite(&sentinel,4,1,stdout)!=1||fwrite(&len,4,1,stdout)!=1||fwrite(msg,len,1,stdout)!=1||fflush(stdout))exit(7);
    }

    void emitActive(){
        const uint8_t msg[1]={1};
        emitRaw(msg,1);
    }

    void emitHide(){
        const uint8_t msg[1]={2};
        emitRaw(msg,1);
    }

    // The place goes from 0 to 65535 on each axis of the captured screen.
    static void emitHold(bool held,uint16_t atX,uint16_t atY){
        std::vector<uint8_t> msg{5,uint8_t(held)};
        putU16Le(msg,atX);
        putU16Le(msg,atY);
        emitRaw(msg.data(),uint32_t(msg.size()));
    }

    void emitUse(uint64_t hash){
        std::vector<uint8_t> msg;
        msg.reserve(9);
        msg.push_back(3);
        putU64Le(msg,hash);
        emitRaw(msg.data(),uint32_t(msg.size()));
    }

    static bool convertShapeToRgba(const DXGI_OUTDUPL_POINTER_SHAPE_INFO& info,const std::vector<uint8_t>& bytes,
                                   uint16_t& outW,uint16_t& outH,uint16_t& outHotX,uint16_t& outHotY,
                                   std::vector<uint8_t>& rgba){
        if(bytes.empty()||info.Width==0||info.Height==0)return false;
        UINT w=info.Width;
        UINT h=(info.Type==DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME)?(info.Height/2):info.Height;
        if(w==0||h==0||w>256||h>256)return false;
        rgba.assign(size_t(w)*h*4,0);
        std::vector<uint8_t> xorMask;
        bool hasXor=false;
        if(info.Type==DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR){
            for(UINT y=0;y<h;++y){
                const size_t srcOff=size_t(y)*info.Pitch;
                if(srcOff+size_t(w)*4>bytes.size())return false;
                for(UINT x=0;x<w;++x){
                    const uint8_t* src=&bytes[srcOff+size_t(x)*4];
                    uint8_t* dst=&rgba[(size_t(y)*w+x)*4];
                    dst[0]=src[2];dst[1]=src[1];dst[2]=src[0];dst[3]=src[3];
                }
            }
        }else if(info.Type==DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR){
            xorMask.assign(size_t(w)*h,0);
            for(UINT y=0;y<h;++y){
                const size_t srcOff=size_t(y)*info.Pitch;
                if(srcOff+size_t(w)*4>bytes.size())return false;
                for(UINT x=0;x<w;++x){
                    const uint8_t* src=&bytes[srcOff+size_t(x)*4];
                    uint8_t* dst=&rgba[(size_t(y)*w+x)*4];
                    if(src[3]==0){
                        dst[0]=src[2];dst[1]=src[1];dst[2]=src[0];dst[3]=255;
                    }else if(src[0]==0&&src[1]==0&&src[2]==0){
                        dst[0]=dst[1]=dst[2]=dst[3]=0;
                    }else{
                        dst[0]=dst[1]=dst[2]=0;dst[3]=255;
                        xorMask[size_t(y)*w+x]=1;
                        hasXor=true;
                    }
                }
            }
        }else if(info.Type==DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME){
            xorMask.assign(size_t(w)*h,0);
            for(UINT y=0;y<h;++y){
                const size_t andOff=size_t(y)*info.Pitch;
                const size_t xorOff=size_t(y+h)*info.Pitch;
                for(UINT x=0;x<w;++x){
                    const size_t bi=x>>3;
                    const uint8_t bit=uint8_t(0x80>>(x&7));
                    if(andOff+bi>=bytes.size()||xorOff+bi>=bytes.size())return false;
                    bool andOn=(bytes[andOff+bi]&bit)!=0;
                    bool xorOn=(bytes[xorOff+bi]&bit)!=0;
                    uint8_t* dst=&rgba[(size_t(y)*w+x)*4];
                    if(andOn&&!xorOn){
                        dst[0]=dst[1]=dst[2]=dst[3]=0;
                    }else if(!andOn&&!xorOn){
                        dst[0]=dst[1]=dst[2]=0;dst[3]=255;
                    }else if(!andOn&&xorOn){
                        dst[0]=dst[1]=dst[2]=255;dst[3]=255;
                    }else{
                        dst[0]=dst[1]=dst[2]=0;dst[3]=255;
                        xorMask[size_t(y)*w+x]=1;
                        hasXor=true;
                    }
                }
            }
        }else{
            return false;
        }
        if(hasXor){
            for(UINT y=0;y<h;++y){
                for(UINT x=0;x<w;++x){
                    if(!xorMask[size_t(y)*w+x])continue;
                    const int dx[4]={-1,1,0,0};
                    const int dy[4]={0,0,-1,1};
                    for(int d=0;d<4;++d){
                        int nx=int(x)+dx[d],ny=int(y)+dy[d];
                        if(nx<0||ny<0||nx>=int(w)||ny>=int(h))continue;
                        uint8_t* n=&rgba[(size_t(ny)*w+size_t(nx))*4];
                        if(n[3]==0){n[0]=255;n[1]=255;n[2]=255;n[3]=220;}
                    }
                }
            }
        }
        outW=uint16_t(w);
        outH=uint16_t(h);
        outHotX=uint16_t(std::min<UINT>(info.HotSpot.x,w-1));
        outHotY=uint16_t(std::min<UINT>(info.HotSpot.y,h-1));
        return true;
    }

    void maybeEmit(bool visible,const DXGI_OUTDUPL_POINTER_SHAPE_INFO& info,const std::vector<uint8_t>& shapeBytes,
                   bool& syncShapeDirty,int srcW,int srcH){
        if(!visible){
            if(!lastSentValid||lastSentVisible){
                emitHide();
                lastSentValid=true;
                lastSentVisible=false;
            }
            return;
        }
        if(!syncShapeDirty&&lastSentValid&&!lastSentVisible){
            if(lastSentHash!=0&&inCache(lastSentHash)){
                emitUse(lastSentHash);
                lastSentVisible=true;
            }
            return;
        }
        if(!syncShapeDirty)return;
        syncShapeDirty=false;
        uint16_t w=0,h=0,hotX=0,hotY=0;
        std::vector<uint8_t> rgba;
        if(!convertShapeToRgba(info,shapeBytes,w,h,hotX,hotY,rgba))return;
        uint16_t sW=uint16_t(std::clamp(srcW,0,65535));
        uint16_t sH=uint16_t(std::clamp(srcH,0,65535));
        uint64_t hash=fnv1a64(&w,2);
        hash=fnv1a64(&h,2,hash);
        hash=fnv1a64(&hotX,2,hash);
        hash=fnv1a64(&hotY,2,hash);
        hash=fnv1a64(&sW,2,hash);
        hash=fnv1a64(&sH,2,hash);
        hash=fnv1a64(rgba.data(),rgba.size(),hash);
        if(lastSentValid&&lastSentVisible&&lastSentHash==hash)return;
        if(inCache(hash)){
            emitUse(hash);
        }else{
            std::vector<uint8_t> msg;
            msg.reserve(21+rgba.size());
            msg.push_back(4);
            putU64Le(msg,hash);
            putU16Le(msg,w);
            putU16Le(msg,h);
            putU16Le(msg,hotX);
            putU16Le(msg,hotY);
            putU16Le(msg,sW);
            putU16Le(msg,sH);
            msg.insert(msg.end(),rgba.begin(),rgba.end());
            emitRaw(msg.data(),uint32_t(msg.size()));
            rememberHash(hash);
        }
        lastSentValid=true;
        lastSentVisible=true;
        lastSentHash=hash;
    }
};

// The duplication only says that the pointer is not on this screen. The system says why.
static PointerSample samplePointer(const RECT& screen){
    PointerSample s;
    CURSORINFO info{};info.cbSize=sizeof info;
    // It fails on the secure desktop. Touch and pen suppress the pointer without taking it.
    if(!GetCursorInfo(&info)||(info.flags&CURSOR_SUPPRESSED))return s;
    s.x=info.ptScreenPos.x;s.y=info.ptScreenPos.y;
    s.visible=(info.flags&CURSOR_SHOWING)&&info.hCursor;
    if(s.visible)return s;
    RECT clip{},front{};
    s.clipped=GetClipCursor(&clip)&&
        (clip.right-clip.left<GetSystemMetrics(SM_CXVIRTUALSCREEN)||
         clip.bottom-clip.top<GetSystemMetrics(SM_CYVIRTUALSCREEN));
    s.turning=(GetAsyncKeyState(VK_RBUTTON)|GetAsyncKeyState(VK_MBUTTON))&0x8000;
    const HWND window=GetForegroundWindow();
    s.fullscreen=window&&GetWindowRect(window,&front)&&front.left<=screen.left&&front.top<=screen.top&&
        front.right>=screen.right&&front.bottom>=screen.bottom;
    return s;
}

static void emitPointerHold(bool held,const RECT& screen){
    POINT at{(screen.left+screen.right)/2,(screen.top+screen.bottom)/2};
    GetPhysicalCursorPos(&at);
    auto place=[](LONG v,LONG from,LONG to){
        const LONG last=std::max<LONG>(1,to-from-1);
        return uint16_t(int64_t(std::clamp<LONG>(v-from,0,last))*65535/last);
    };
    CursorSyncEmitter::emitHold(held,place(at.x,screen.left,screen.right),place(at.y,screen.top,screen.bottom));
}

// A value whose call fails stays as it was.
static HostTraits readHostTraits(HMONITOR monitor,HostTraits t){
    using MonitorDpi=HRESULT(WINAPI*)(HMONITOR,int,UINT*,UINT*);
    using SystemDpi=UINT(WINAPI*)();
    auto find=[](HMODULE dll,const char* name){
        return dll?reinterpret_cast<void*>(GetProcAddress(dll,name)):nullptr;
    };
    static const auto monitorDpi=reinterpret_cast<MonitorDpi>(
        find(LoadLibraryExW(L"shcore.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32),"GetDpiForMonitor"));
    static const auto systemDpi=reinterpret_cast<SystemDpi>(find(GetModuleHandleW(L"user32.dll"),"GetDpiForSystem"));
    UINT dpi=0,dpiY=0,lines=0,chars=0;
    if(monitorDpi){if(FAILED(monitorDpi(monitor,0/*MDT_EFFECTIVE_DPI*/,&dpi,&dpiY)))dpi=0;}
    else if(systemDpi)dpi=systemDpi();
    if(dpi)t.dpi=uint16_t(std::min(dpi,0xFFFFu));
    if(SystemParametersInfoW(SPI_GETWHEELSCROLLLINES,0,&lines,0))t.wheelLines=HostTraits::wheel(lines);
    if(SystemParametersInfoW(SPI_GETWHEELSCROLLCHARS,0,&chars,0))t.wheelChars=HostTraits::wheel(chars);
    return t;
}

static void emitHostTraits(const HostTraits& t){
    const auto msg=t.message();
    CursorSyncEmitter::emitRaw(msg.data(),uint32_t(msg.size()));
    fprintf(stderr,"host_traits dpi=%u wheel_lines=%u wheel_chars=%u\n",t.dpi,t.wheelLines,t.wheelChars);
}

// GPU hardware cursor compositor for direct IDXGIOutputDuplication.
// Supports COLOR (alpha blend), MASKED_COLOR (alpha==0 replace, else XOR),
// and MONOCHROME (AND/XOR packed into alpha/color channels on upload).
struct CursorCompositor {
    ComPtr<ID3D11VertexShader> vs;
    ComPtr<ID3D11PixelShader> ps;
    ComPtr<ID3D11Buffer> params;
    ComPtr<ID3D11Texture2D> desktopTex;
    ComPtr<ID3D11ShaderResourceView> desktopSrv;
    ComPtr<ID3D11Texture2D> compositedTex;
    ComPtr<ID3D11RenderTargetView> compositedRtv;
    ComPtr<ID3D11Texture2D> cursorTex;
    ComPtr<ID3D11ShaderResourceView> cursorSrv;
    UINT texW=0,texH=0;
    UINT curW=0,curH=0;
    bool visible=false;
    POINT pos{0,0};
    DXGI_OUTDUPL_POINTER_SHAPE_INFO shapeInfo{};
    std::vector<uint8_t> shapeBytes;
    bool shapeDirty=false;
    bool ready=false;

    struct alignas(16) Params {
        float cursorPos[2];
        float cursorSize[2];
        float screenSize[2];
        uint32_t mode;
        uint32_t pad;
    };

    bool init(ID3D11Device* dev,UINT width,UINT height){
        if(!ready){
            static const char* hlsl =
                "cbuffer Params : register(b0) {"
                "  float2 cursorPos;"
                "  float2 cursorSize;"
                "  float2 screenSize;"
                "  uint mode;"
                "  uint pad;"
                "};"
                "Texture2D<float4> desktopTex : register(t0);"
                "Texture2D<float4> cursorTex : register(t1);"
                "float4 VSMain(uint id : SV_VertexID) : SV_POSITION {"
                "  float2 uv = float2(id & 1, (id >> 1) & 1);"
                "  float2 px = cursorPos + uv * cursorSize;"
                "  float2 ndc = float2(px.x / screenSize.x * 2.0 - 1.0, 1.0 - px.y / screenSize.y * 2.0);"
                "  return float4(ndc, 0.0, 1.0);"
                "}"
                "uint3 xorRgb(float3 a, float3 b) {"
                "  uint3 ua = (uint3)round(saturate(a) * 255.0);"
                "  uint3 ub = (uint3)round(saturate(b) * 255.0);"
                "  return ua ^ ub;"
                "}"
                "float4 PSMain(float4 svpos : SV_POSITION) : SV_Target {"
                "  int2 dstCoord = int2(svpos.xy);"
                "  int2 srcCoord = dstCoord - int2(cursorPos);"
                "  float4 dst = desktopTex.Load(int3(dstCoord, 0));"
                "  if (srcCoord.x < 0 || srcCoord.y < 0 || srcCoord.x >= int(cursorSize.x) || srcCoord.y >= int(cursorSize.y)) return dst;"
                "  float4 cur = cursorTex.Load(int3(srcCoord, 0));"
                "  if (mode == 2) {"
                "    float3 rgb = cur.rgb * cur.a + dst.rgb * (1.0 - cur.a);"
                "    return float4(rgb, 1.0);"
                "  } else if (mode == 4) {"
                "    if (cur.a < 0.5) return float4(cur.rgb, 1.0);"
                "    uint3 xr = xorRgb(dst.rgb, cur.rgb);"
                "    return float4(float3(xr) / 255.0, 1.0);"
                "  } else {"
                "    uint3 ud = (uint3)round(saturate(dst.rgb) * 255.0);"
                "    uint3 ux = (uint3)round(saturate(cur.rgb) * 255.0);"
                "    uint mask = cur.a > 0.5 ? 255u : 0u;"
                "    uint3 res = (ud & mask) ^ ux;"
                "    return float4(float3(res) / 255.0, 1.0);"
                "  }"
                "}";
            if(!hlsl_cache::createVertexShader(dev,hlsl,"VSMain",vs.ReleaseAndGetAddressOf()))return false;
            if(!hlsl_cache::createPixelShader(dev,hlsl,"PSMain",ps.ReleaseAndGetAddressOf()))return false;
            D3D11_BUFFER_DESC bd{};
            bd.ByteWidth=sizeof(Params);
            bd.Usage=D3D11_USAGE_DEFAULT;
            bd.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
            if(FAILED(dev->CreateBuffer(&bd,nullptr,&params)))return false;
            ready=true;
        }
        if(texW!=width||texH!=height||!desktopTex||!compositedTex){
            desktopTex.Reset();desktopSrv.Reset();
            compositedTex.Reset();compositedRtv.Reset();
            D3D11_TEXTURE2D_DESC td{};
            td.Width=width;td.Height=height;
            td.MipLevels=1;td.ArraySize=1;
            td.Format=DXGI_FORMAT_B8G8R8A8_UNORM;
            td.SampleDesc.Count=1;
            td.Usage=D3D11_USAGE_DEFAULT;
            td.BindFlags=D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE;
            if(FAILED(dev->CreateTexture2D(&td,nullptr,&desktopTex)))return false;
            if(FAILED(dev->CreateShaderResourceView(desktopTex.Get(),nullptr,&desktopSrv)))return false;
            if(FAILED(dev->CreateTexture2D(&td,nullptr,&compositedTex)))return false;
            if(FAILED(dev->CreateRenderTargetView(compositedTex.Get(),nullptr,&compositedRtv)))return false;
            texW=width;texH=height;
        }
        return true;
    }

    void uploadShape(ID3D11Device* dev){
        if(!shapeDirty)return;
        shapeDirty=false;
        cursorTex.Reset();cursorSrv.Reset();curW=curH=0;
        if(shapeBytes.empty()||shapeInfo.Width==0||shapeInfo.Height==0)return;
        UINT w=shapeInfo.Width;
        UINT h=(shapeInfo.Type==DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME)?(shapeInfo.Height/2):shapeInfo.Height;
        if(w==0||h==0)return;
        std::vector<uint8_t> bgra(size_t(w)*h*4,0);
        if(shapeInfo.Type==DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR||
           shapeInfo.Type==DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR){
            for(UINT y=0;y<h;++y){
                const size_t srcOff=size_t(y)*shapeInfo.Pitch;
                if(srcOff+size_t(w)*4>shapeBytes.size())return;
                memcpy(&bgra[size_t(y)*w*4],&shapeBytes[srcOff],size_t(w)*4);
            }
        }else if(shapeInfo.Type==DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME){
            for(UINT y=0;y<h;++y){
                const size_t andOff=size_t(y)*shapeInfo.Pitch;
                const size_t xorOff=size_t(y+h)*shapeInfo.Pitch;
                for(UINT x=0;x<w;++x){
                    const size_t bi=x>>3;
                    const uint8_t bit=uint8_t(0x80>>(x&7));
                    if(andOff+bi>=shapeBytes.size()||xorOff+bi>=shapeBytes.size())return;
                    bool andOn=(shapeBytes[andOff+bi]&bit)!=0;
                    bool xorOn=(shapeBytes[xorOff+bi]&bit)!=0;
                    uint8_t* px=&bgra[(size_t(y)*w+x)*4];
                    px[0]=px[1]=px[2]=xorOn?255:0;
                    px[3]=andOn?255:0;
                }
            }
        }else{
            return;
        }
        D3D11_TEXTURE2D_DESC cd{};
        cd.Width=w;cd.Height=h;cd.MipLevels=1;cd.ArraySize=1;
        cd.Format=DXGI_FORMAT_B8G8R8A8_UNORM;cd.SampleDesc.Count=1;
        cd.Usage=D3D11_USAGE_IMMUTABLE;cd.BindFlags=D3D11_BIND_SHADER_RESOURCE;
        D3D11_SUBRESOURCE_DATA initData{bgra.data(),w*4,0};
        if(SUCCEEDED(dev->CreateTexture2D(&cd,&initData,&cursorTex))&&
           SUCCEEDED(dev->CreateShaderResourceView(cursorTex.Get(),nullptr,&cursorSrv))){
            curW=w;curH=h;
        }
    }

    ID3D11Texture2D* composite(ID3D11Device* dev,ID3D11DeviceContext* ctx){
        if(!visible||shapeBytes.empty())return desktopTex.Get();
        uploadShape(dev);
        if(!cursorSrv||curW==0||curH==0)return desktopTex.Get();
        ctx->CopyResource(compositedTex.Get(),desktopTex.Get());
        Params p{};
        p.cursorPos[0]=float(pos.x);
        p.cursorPos[1]=float(pos.y);
        p.cursorSize[0]=float(curW);
        p.cursorSize[1]=float(curH);
        p.screenSize[0]=float(texW);
        p.screenSize[1]=float(texH);
        p.mode=shapeInfo.Type;
        ctx->UpdateSubresource(params.Get(),0,nullptr,&p,0,0);

        D3D11_VIEWPORT vp{0,0,float(texW),float(texH),0,1};
        ctx->RSSetViewports(1,&vp);
        ID3D11RenderTargetView* rtv=compositedRtv.Get();
        ctx->OMSetRenderTargets(1,&rtv,nullptr);
        ctx->OMSetBlendState(nullptr,nullptr,0xffffffff);
        ctx->IASetInputLayout(nullptr);
        ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        ctx->VSSetShader(vs.Get(),nullptr,0);
        ctx->VSSetConstantBuffers(0,1,params.GetAddressOf());
        ctx->PSSetShader(ps.Get(),nullptr,0);
        ctx->PSSetConstantBuffers(0,1,params.GetAddressOf());
        ID3D11ShaderResourceView* srvs[2]={desktopSrv.Get(),cursorSrv.Get()};
        ctx->PSSetShaderResources(0,2,srvs);
        ctx->Draw(4,0);
        ID3D11ShaderResourceView* nullSrvs[2]={nullptr,nullptr};
        ctx->PSSetShaderResources(0,2,nullSrvs);
        ID3D11RenderTargetView* nullRtv=nullptr;
        ctx->OMSetRenderTargets(1,&nullRtv,nullptr);
        return compositedTex.Get();
    }
};

using Clock=std::chrono::steady_clock;
static double now(){return std::chrono::duration<double>(Clock::now().time_since_epoch()).count();}

// One line per second on stderr with what the capture did in that second. The host
// (desktop/src/metrics.rs) turns it into the capture_* columns of the session CSV.
struct CaptureTick{
    double since=0,encSum=0,encMax=0,writeMax=0;
    unsigned encodedCount=0,desktopCount=0,merged=0,mergedMax=0;
    // accumulated > 1 means the compositor presented more than once since the last
    // AcquireNextFrame, so accumulated-1 presents never became a stream frame.
    void acquired(UINT accumulated){
        ++desktopCount;
        if(accumulated>1){
            merged+=accumulated-1;
            mergedMax=std::max(mergedMax,unsigned(accumulated-1));
        }
    }
    void encoded(double encMs,double writeMs){
        ++encodedCount;
        encSum+=encMs;
        encMax=std::max(encMax,encMs);
        writeMax=std::max(writeMax,writeMs);
    }
    void maybePrint(double t){
        if(since==0){since=t;return;}
        if(t-since<1.0)return;
        fprintf(stderr,"capture_tick encoded=%u desktop=%u merged=%u merged_max=%u enc_ms=%.2f enc_max_ms=%.2f write_max_ms=%.2f\n",
            encodedCount,desktopCount,merged,mergedMax,encodedCount?encSum/encodedCount:0.0,encMax,writeMax);
        fflush(stderr);
        *this=CaptureTick{};
        since=t;
    }
};

static void enablePerMonitorDpiAwareness(){
    if(HMODULE user32=GetModuleHandleW(L"user32.dll")){
        using SetDpiCtxFn=BOOL(WINAPI*)(HANDLE);
        if(auto fn=reinterpret_cast<SetDpiCtxFn>(GetProcAddress(user32,"SetProcessDpiAwarenessContext"))){
            if(fn(reinterpret_cast<HANDLE>(intptr_t(-4))))return;
        }
    }
    SetProcessDPIAware();
}

static void wakeDisplayPower(){
    SetThreadExecutionState(ES_CONTINUOUS|ES_DISPLAY_REQUIRED|ES_SYSTEM_REQUIRED);
    INPUT in[2]{};
    in[0].type=INPUT_MOUSE;
    in[0].mi.dwFlags=MOUSEEVENTF_MOVE;
    in[0].mi.dx=1;
    in[0].mi.dy=0;
    in[1].type=INPUT_MOUSE;
    in[1].mi.dwFlags=MOUSEEVENTF_MOVE;
    in[1].mi.dx=-1;
    in[1].mi.dy=0;
    SendInput(2,in,sizeof(INPUT));
}

struct DisplayAwakeGuard {
    bool active=false;
    explicit DisplayAwakeGuard(bool enable):active(enable){
        if(active)wakeDisplayPower();
    }
    ~DisplayAwakeGuard(){
        if(active)SetThreadExecutionState(ES_CONTINUOUS);
    }
};

static bool seedDesktopFromGdi(AVD3D11VADeviceContext* d3dCtx,ID3D11Texture2D* dstTex,const RECT& deskRect,int srcW,int srcH){
    if(!d3dCtx||!dstTex||srcW<2||srcH<2)return false;
    if((deskRect.right-deskRect.left)!=srcW||(deskRect.bottom-deskRect.top)!=srcH)return false;
    HDC screenDc=GetDC(nullptr);
    if(!screenDc)return false;
    HDC memDc=CreateCompatibleDC(screenDc);
    if(!memDc){ReleaseDC(nullptr,screenDc);return false;}
    BITMAPINFO bmi{};
    bmi.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
    bmi.bmiHeader.biWidth=srcW;
    bmi.bmiHeader.biHeight=-srcH;
    bmi.bmiHeader.biPlanes=1;
    bmi.bmiHeader.biBitCount=32;
    bmi.bmiHeader.biCompression=BI_RGB;
    void* bits=nullptr;
    HBITMAP dib=CreateDIBSection(screenDc,&bmi,DIB_RGB_COLORS,&bits,nullptr,0);
    if(!dib||!bits){
        if(dib)DeleteObject(dib);
        DeleteDC(memDc);
        ReleaseDC(nullptr,screenDc);
        return false;
    }
    HGDIOBJ oldBmp=SelectObject(memDc,dib);
    BOOL ok=BitBlt(memDc,0,0,srcW,srcH,screenDc,deskRect.left,deskRect.top,SRCCOPY|CAPTUREBLT);
    if(ok){
        GdiFlush();
        d3dCtx->lock(d3dCtx->lock_ctx);
        d3dCtx->device_context->UpdateSubresource(dstTex,0,nullptr,bits,UINT(srcW*4),0);
        d3dCtx->unlock(d3dCtx->lock_ctx);
    }
    if(oldBmp)SelectObject(memDc,oldBmp);
    DeleteObject(dib);
    DeleteDC(memDc);
    ReleaseDC(nullptr,screenDc);
    return ok!=FALSE;
}

// What the client hears of the pointer and the screen besides the shapes. It goes on when another
// route takes the capture over.
struct PointerFeed {
    PointerHold hold;
    HostTraitsFeed traits;
    double sampled=0;

    void start(HMONITOR monitor){
        traits.last=readHostTraits(monitor,traits.last);
        emitHostTraits(traits.last);
    }

    void poll(const DXGI_OUTPUT_DESC& screen){
        const double at=now();
        if(at-sampled<0.004)return;
        sampled=at;
        if(hold.update(samplePointer(screen.DesktopCoordinates),at)){
            emitPointerHold(hold.held,screen.DesktopCoordinates);
            fprintf(stderr,"pointer_hold=%d\n",int(hold.held));
        }
        if(traits.due(at)&&traits.changed(readHostTraits(screen.Monitor,traits.last)))emitHostTraits(traits.last);
    }
};

static unsigned parseOutputIdx(const char* selector){
    if(!selector)return 0;
    const char* p=strstr(selector,"output_idx=");
    if(!p)return 0;
    int idx=atoi(p+11);
    return (idx>=0&&idx<32)?UINT(idx):0;
}

// Returns 0 on clean exit, 100 to request fallback to legacy ddagrab filter, or exits on fatal error.
static int runDirectDxgi(const char* selectorArg,const char* encName,const AVCodec* encoder,int fps,int& rate,int limit,bool tenBit,
                         const wchar_t* expected,const wchar_t* identity,HANDLE control,bool commands,
                         bool& headerWritten,bool& localCursorActive,PointerFeed& pointer){
    UINT currentAdapterIdx=0;
    auto openHwDeviceForAdapter=[](UINT adapterIdx,AVBufferRef*& outHwDev,AVD3D11VADeviceContext*& outD3dCtx)->bool{
        av_buffer_unref(&outHwDev);
        outD3dCtx=nullptr;
        char adapterStr[16]{};
        snprintf(adapterStr,sizeof(adapterStr),"%u",adapterIdx);
        const char* devArg=(adapterIdx==0)?nullptr:adapterStr;
        if(av_hwdevice_ctx_create(&outHwDev,AV_HWDEVICE_TYPE_D3D11VA,devArg,nullptr,0)<0)return false;
        auto devCtx=(AVHWDeviceContext*)outHwDev->data;
        auto ctx=(AVD3D11VADeviceContext*)devCtx->hwctx;
        if(!ctx||!ctx->device||!ctx->device_context||!ctx->video_device||!ctx->video_context){
            av_buffer_unref(&outHwDev);
            return false;
        }
        ComPtr<ID3D10Multithread> mt;
        if(SUCCEEDED(ctx->device->QueryInterface(IID_PPV_ARGS(&mt)))){
            mt->SetMultithreadProtected(TRUE);
        }
        setGpuRealtimePriority(ctx->device);
        outD3dCtx=ctx;
        return true;
    };
    AVBufferRef* hwDev=nullptr;
    AVD3D11VADeviceContext* d3dCtx=nullptr;
    if(!openHwDeviceForAdapter(0,hwDev,d3dCtx))return 100;

    const bool dynamicOptionOff=getenv("STREAM_DYNAMIC_NVENC")&&atoi(getenv("STREAM_DYNAMIC_NVENC"))==0;
    bool dynamic=!dynamicOptionOff;
    bool trace=getenv("STREAM_TRACE")!=nullptr;
    const unsigned char encId=!strcmp(encName,"h264_nvenc")?1:!strcmp(encName,"hevc_nvenc")?2:3;
    const bool yuv444Req=(encId!=3)&&getenv("STREAM_YUV444")&&!strcmp(getenv("STREAM_YUV444"),"1");
    const bool gameMode=getenv("STREAM_GAME_MODE")&&!strcmp(getenv("STREAM_GAME_MODE"),"1");
    const bool wantNativeNvenc=!getenv("STREAM_NATIVE_NVENC")||strcmp(getenv("STREAM_NATIVE_NVENC"),"0")!=0;
    const bool cursorSyncEnabled=getenv("STREAM_CURSOR_SYNC")&&!strcmp(getenv("STREAM_CURSOR_SYNC"),"1");
    localCursorActive=cursorSyncEnabled;
    bool pendingCursor=false;
    bool cursorModeChanged=false;
    RfiParser rfiParser;
    RatePace ratePace;
    RateFloor rateFloor(fps);
    CursorSyncEmitter cursorEmitter;
    CaptureRecovery recovery;
    int count=0,width=0,height=0,outW=0,outH=0,keys=0,epoch=0,lastKey=0;
    double start=0,sumMs=0,maxMs=0,sumConvMs=0,sumEncMs=0,sumSteadyMs=0,lastPacket=0,lastRestart=-1;
    int steadyCount=0,desktopHits=0,idleHits=0,waitTimeouts=0;
    CaptureTick tick;
    std::vector<double> frameMs;
    frameMs.reserve(2048);
    int digits=-1,pendingRate=0;
    bool recover=false;
    bool forceNextIdr=false;
    bool accessWaitLogged=false;
    double sessionBegin=now();
    double accessDeniedSince=0.0;
    bool emittedAccessDenied=false;
    bool emittedNoFrames=false;
    bool emittedFirstFrame=false;
    bool zeroCopyDisabled=false;
    AVFrame* packetFrame=av_frame_alloc();
    AVPacket* packet=av_packet_alloc();
    if(!packetFrame||!packet)exit(2);

    do{
        recover=false;
        if(parentPipeClosed(control,commands))break;
        unsigned selected=parseOutputIdx(selectorArg);
        if(expected){
            CaptureRoute route;
            if(outputs(&route,expected,identity)!=0||!route.resolve()){
                if(count==0&&!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");exit(9);}
                recovery.retry();Sleep(150);recover=true;continue;
            }
            selected=*route.resolve();
            fprintf(stderr,"capture_output_index=%u\n",selected);
        }
        ResolvedDxgiOutput resolved{};
        UINT localOutputIdx=selected;
        if(findGlobalOutput(selected,resolved)){
            localOutputIdx=resolved.localOutputIdx;
            if(resolved.adapterIdx!=currentAdapterIdx){
                if(!openHwDeviceForAdapter(resolved.adapterIdx,hwDev,d3dCtx)){
                    av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
                    fprintf(stderr,"direct_dxgi=fallback reason=adapter_%u\n",resolved.adapterIdx);
                    return 100;
                }
                currentAdapterIdx=resolved.adapterIdx;
            }
        }
        ComPtr<IDXGIDevice> dxgiDev;
        ComPtr<IDXGIAdapter> adapter;
        ComPtr<IDXGIOutput> output;
        ComPtr<IDXGIOutput1> output1;
        ComPtr<IDXGIOutput5> output5;
        ComPtr<IDXGIOutputDuplication> dupl;
        DXGI_OUTPUT_DESC outDesc{};
        if(FAILED(d3dCtx->device->QueryInterface(IID_PPV_ARGS(&dxgiDev)))||
           FAILED(dxgiDev->GetAdapter(&adapter))||
           FAILED(adapter->EnumOutputs(localOutputIdx,&output))||
           FAILED(output->GetDesc(&outDesc))||
           outDesc.Rotation!=DXGI_MODE_ROTATION_IDENTITY||
           FAILED(output.As(&output1))){
            av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
            fprintf(stderr,"direct_dxgi=fallback reason=output_or_rotation\n");
            return 100;
        }
        HRESULT dupHr=E_NOINTERFACE;
        if(SUCCEEDED(output.As(&output5))){
            static const DXGI_FORMAT kDupFormats[]={
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                DXGI_FORMAT_R10G10B10A2_UNORM
            };
            // With Windows HDR on, an SDR session must ask for BGRA only: the direct encoder takes nothing else.
            const char* sdrOpt=getenv("STREAM_DUPLICATE_SDR");
            const bool sdrOnly=!tenBit&&(!sdrOpt||strcmp(sdrOpt,"0")!=0);
            dupHr=output5->DuplicateOutput1(
                d3dCtx->device,0,
                sdrOnly?1u:UINT(sizeof(kDupFormats)/sizeof(kDupFormats[0])),
                kDupFormats,&dupl);
        }
        if(FAILED(dupHr)&&(dupHr==E_NOINTERFACE||dupHr==E_NOTIMPL||dupHr==DXGI_ERROR_UNSUPPORTED)){
            dupHr=output1->DuplicateOutput(d3dCtx->device,&dupl);
        }
        if(dupHr==DXGI_ERROR_UNSUPPORTED){
            av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
            fprintf(stderr,"direct_dxgi=fallback reason=dup_%08lx\n",dupHr);
            return 100;
        }
        if(dupHr==E_ACCESSDENIED||dupHr==DXGI_ERROR_ACCESS_LOST){
            if(accessDeniedSince<=0.0){accessDeniedSince=now();fprintf(stderr,"capture_access=lost\n");fflush(stderr);}
            const double deniedElapsed=now()-accessDeniedSince;
            if(deniedElapsed>=2.0&&!emittedAccessDenied){
                fprintf(stderr,"capture_status=waiting_access_denied hr=%08lx\n",dupHr);
                fflush(stderr);
                emittedAccessDenied=true;
            }
            if(count==0&&deniedElapsed>=4.0){
                fprintf(stderr,"capture_status=no_frames_timeout reason=access_denied hr=%08lx\n",dupHr);
                fprintf(stderr,"capture_access=back\n"); // Another route takes over.
                fflush(stderr);
                av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
                return 100;
            }
            if(count>0){
                if(!accessWaitLogged){
                    fprintf(stderr,"capture_access_wait=1 hr=%08lx\n",dupHr);
                    accessWaitLogged=true;
                }
                forceNextIdr=true;
                Sleep(200);
                recover=true;
                continue;
            }
            if(dupHr==E_ACCESSDENIED){
                av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
                fprintf(stderr,"capture_access=back\n");
                fprintf(stderr,"direct_dxgi=fallback reason=dup_%08lx\n",dupHr);
                return 100;
            }
        }
        if(FAILED(dupHr)){
            if(!recovery.available()){fprintf(stderr,"DuplicateOutput %08lx\n",dupHr);exit(5);}
            recovery.retry();Sleep(150);recover=true;continue;
        }
        if(accessDeniedSince>0.0){fprintf(stderr,"capture_access=back\n");fflush(stderr);}
        accessWaitLogged=false;
        accessDeniedSince=0.0;
        emittedAccessDenied=false;
        if(expected&&!correctDisplayDevice(d3dCtx->device,localOutputIdx,expected,identity)){
            if(!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");exit(9);}
            recovery.retry();Sleep(150);recover=true;continue;
        }
        DXGI_OUTDUPL_DESC duplDesc{};dupl->GetDesc(&duplDesc);
        const DXGI_RATIONAL refresh=duplDesc.ModeDesc.RefreshRate;
        const double sourceHz=refresh.Denominator?double(refresh.Numerator)/refresh.Denominator:0;
        // A monitor slower than the request caps the frame rate that really goes out.
        const int effectiveFps=sourceHz>=1?std::min(fps,int(sourceHz+0.5)):fps;
        int srcW=int(duplDesc.ModeDesc.Width),srcH=int(duplDesc.ModeDesc.Height);
        if(srcW<2||srcH<2){recover=true;continue;}
        int tgtW=0,tgtH=0;
        computeTargetSize(srcW,srcH,tgtW,tgtH);
        if(width==0){width=srcW;height=srcH;outW=tgtW;outH=tgtH;}
        else if(srcW!=width||srcH!=height){
            // Resolution changed on same output — reconfigure cleanly.
            width=srcW;height=srcH;outW=tgtW;outH=tgtH;
        }

        CursorCompositor compositor;
        if(!compositor.init(d3dCtx->device,UINT(srcW),UINT(srcH))){
            av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
            fprintf(stderr,"direct_dxgi=fallback reason=compositor\n");
            return 100;
        }
        Nv12 converter;
        NativeNvenc nativeNvenc;
        bool nativeActive=false;
        bool nativeFailed=false;
        bool ffConverterOpened=false;
        std::vector<uint8_t> nativeOut;
        AVCodecContext* c=nullptr;
        bool hasDesktop=false;
        bool gdiSeeded=false;
        double duplStart=now();
        bool pendingDirty=false;
        bool pendingDesktopDirty=false;
        bool syncShapeDirty=false;
        bool seenMouseUpdate=false;
        bool formatChecked=false;
        double lastCapStart=0;
        CapturePace pace(rateFloor.fps(),sourceHz);
        auto settle=[&](double at,size_t bytes,bool key){
            if(!rateFloor.encoded(at,bytes,key,rate))return;
            pace.setFps(rateFloor.fps());
            fprintf(stderr,"capture_fps=%.0f kbps=%d reason=encoder_floor\n",rateFloor.fps(),rate);
        };
        const double idleInterval=1.0/6.0;
        cursorEmitter.resetCache();
        fprintf(stderr,"capture_mode=direct_dxgi source_size=%dx%d target_size=%dx%d cursor_sync=%d\n",srcW,srcH,outW,outH,int(cursorSyncEnabled));
        if(wantNativeNvenc){
            d3dCtx->lock(d3dCtx->lock_ctx);
            nativeActive=nativeNvenc.open(d3dCtx->device,d3dCtx->device_context,d3dCtx->video_device,d3dCtx->video_context,
                encId,srcW,srcH,outW,outH,fps,rate,yuv444Req,tenBit,gameMode);
            d3dCtx->unlock(d3dCtx->lock_ctx);
            if(nativeActive){
                ratePace.opened(rate);
                fprintf(stderr,"native_nvenc=1 codec=%s %dx%d yuv444=%d ten=%d game=%d rfi=%d intra_refresh=%d cbr=%d async=%d split=%d hlsl_nv12=%d argb=%d twopass=%d refs=%d slices=%d\n",
                    encName,outW,outH,int(nativeNvenc.yuv444),int(nativeNvenc.tenBit),int(gameMode),
                    int(nativeNvenc.rfiSupported),int(nativeNvenc.intraRefreshActive),
                    int(nativeNvenc.useCbr),int(nativeNvenc.useAsync),nativeNvenc.splitMode,
                    int(nativeNvenc.useHlslNv12),int(nativeNvenc.useDirectArgb),nativeNvenc.twoPassMode,nativeNvenc.refCount,nativeNvenc.slicesPerFrame);
            }else{
                nativeFailed=true;
                fprintf(stderr,"native_nvenc=fallback\n");
            }
        }
        recovery.begin(now());

        while(!count||!limit||now()-start<limit){
            if(parentPipeClosed(control,commands))break;
            bool force=forceNextIdr;
            pollStdinCommands(control,commands,rate,digits,pendingRate,force,recover,recovery.available(),
                cursorSyncEnabled,pendingCursor,localCursorActive,cursorModeChanged,&rfiParser);
            if(recover)break;
            // Without a picture the loop starts over before reaching the encoder.
            bool change=hasDesktop&&ratePace.due(rate,now(),nativeActive);
            if(rfiParser.hasRfi){
                rfiParser.hasRfi=false;
                if(nativeActive&&nativeNvenc.rfiSupported){
                    if(!nativeNvenc.invalidateRefFrames(rfiParser.outFirst,rfiParser.outLast))force=true;
                    else fprintf(stderr,"rfi=%u:%u\n",rfiParser.outFirst,rfiParser.outLast);
                }else{
                    force=true;
                }
            }

            double tPre=now();
            double activeMin=pendingDesktopDirty?0.90:0.95;
            UINT waitMs=2;
            if(hasDesktop&&(force||change||count==0||cursorModeChanged)){
                waitMs=0;
            }else if(hasDesktop&&pendingDirty){
                double rem=pace.dueAt(lastCapStart,activeMin)-tPre;
                waitMs=(rem<=0.0005)?0u:UINT(std::min(2,std::max(1,int(std::floor(rem*1000.0)))));
            }
            bool desktopChanged=false;
            bool cursorChanged=false;
            DXGI_OUTDUPL_FRAME_INFO fi{};
            ComPtr<IDXGIResource> res;
            HRESULT hr=dupl->AcquireNextFrame(waitMs,&fi,&res);
            bool zeroCopyHeld=false;
            ID3D11Texture2D* directTex=nullptr;
            ComPtr<ID3D11Texture2D> heldFrameTex;
            const bool zeroCopyOpt=!getenv("STREAM_ZERO_COPY_DXGI")||strcmp(getenv("STREAM_ZERO_COPY_DXGI"),"0")!=0;
            tick.maybePrint(now());
            if(cursorSyncEnabled&&headerWritten)pointer.poll(outDesc);
            if(hr==S_OK){
                if(fi.LastPresentTime.QuadPart!=0){
                    tick.acquired(fi.AccumulatedFrames);
                    pace.presented(now(),fi.AccumulatedFrames);
                }
                if(hasDesktop||fi.LastPresentTime.QuadPart!=0){
                    recovery.received(now());
                }
                if(fi.LastPresentTime.QuadPart!=0){
                    ComPtr<ID3D11Texture2D> frameTex;
                    if(SUCCEEDED(res.As(&frameTex))){
                        if(!formatChecked){
                            D3D11_TEXTURE2D_DESC td{};frameTex->GetDesc(&td);
                            if(td.Format!=DXGI_FORMAT_B8G8R8A8_UNORM){
                                dupl->ReleaseFrame();
                                avcodec_free_context(&c);
                                av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
                                fprintf(stderr,"direct_dxgi=fallback reason=format_%d\n",int(td.Format));
                                return 100;
                            }
                            formatChecked=true;
                        }
                        if(!zeroCopyDisabled&&zeroCopyOpt&&nativeActive&&(localCursorActive||!compositor.visible||compositor.shapeBytes.empty())&&hasDesktop&&fi.LastMouseUpdateTime.QuadPart==0){
                            // Zero-copy direct pass: encode straight from DXGI acquired surface, no CopyResource.
                            heldFrameTex=frameTex;
                            directTex=heldFrameTex.Get();
                            zeroCopyHeld=true;
                        }else{
                            d3dCtx->lock(d3dCtx->lock_ctx);
                            d3dCtx->device_context->CopyResource(compositor.desktopTex.Get(),frameTex.Get());
                            d3dCtx->unlock(d3dCtx->lock_ctx);
                        }
                        hasDesktop=true;
                        desktopChanged=true;
                        ++desktopHits;
                    }
                }
                if(fi.LastMouseUpdateTime.QuadPart!=0){
                    seenMouseUpdate=true;
                    bool prevVis=compositor.visible;
                    compositor.visible=fi.PointerPosition.Visible!=FALSE;
                    compositor.pos=fi.PointerPosition.Position;
                    cursorChanged=true;
                    if(fi.PointerShapeBufferSize>0){
                        compositor.shapeBytes.resize(fi.PointerShapeBufferSize);
                        UINT needed=0;
                        HRESULT shr=dupl->GetFramePointerShape(fi.PointerShapeBufferSize,
                            compositor.shapeBytes.data(),&needed,&compositor.shapeInfo);
                        if(SUCCEEDED(shr)){
                            compositor.shapeBytes.resize(needed);
                            compositor.shapeDirty=true;
                            syncShapeDirty=true;
                        }else{
                            compositor.shapeBytes.clear();
                        }
                    }
                    if(cursorSyncEnabled&&headerWritten&&(syncShapeDirty||prevVis!=compositor.visible)){
                        cursorEmitter.maybeEmit(compositor.visible,compositor.shapeInfo,compositor.shapeBytes,syncShapeDirty,srcW,srcH);
                    }
                }
                if(!zeroCopyHeld){
                    dupl->ReleaseFrame();
                }
                if(desktopChanged){pendingDirty=true;pendingDesktopDirty=true;}
                else if(!localCursorActive&&cursorChanged){pendingDirty=true;}
            }else if(hr==DXGI_ERROR_WAIT_TIMEOUT){
                ++waitTimeouts;
            }else if(hr==DXGI_ERROR_ACCESS_LOST||hr==E_ACCESSDENIED){
                fprintf(stderr,"AcquireNextFrame %08lx\n",hr);
                if(count>0){forceNextIdr=true;recover=true;break;}
                if(!recovery.available())exit(5);
                recover=true;break;
            }else if(hr==DXGI_ERROR_INVALID_CALL){
                fprintf(stderr,"AcquireNextFrame %08lx\n",hr);
                if(count>0){forceNextIdr=true;recover=true;break;}
                if(!recovery.available())exit(5);
                recover=true;break;
            }else{
                fprintf(stderr,"AcquireNextFrame unexpected %08lx\n",hr);
                if(count>0){forceNextIdr=true;recover=true;break;}
                if(!recovery.available())exit(5);
                recover=true;break;
            }

            // Always allow GDI seed fallback even when mouse-move events return S_OK with LastPresentTime == 0.
            if(!hasDesktop&&!gdiSeeded&&(now()-duplStart>=0.06)){
                wakeDisplayPower();
                if(seedDesktopFromGdi(d3dCtx,compositor.desktopTex.Get(),outDesc.DesktopCoordinates,srcW,srcH)){
                    hasDesktop=true;
                    gdiSeeded=true;
                    pendingDirty=true;
                    pendingDesktopDirty=true;
                    recovery.received(now());
                    fprintf(stderr,"capture_seed=gdi %dx%d\n",srcW,srcH);
                    fflush(stderr);
                }
            }
            if(count==0&&!emittedNoFrames&&(now()-sessionBegin>=4.0)){
                emittedNoFrames=true;
                fprintf(stderr,"capture_status=no_frames_timeout\n");
                fflush(stderr);
                if(!hasDesktop&&seedDesktopFromGdi(d3dCtx,compositor.desktopTex.Get(),outDesc.DesktopCoordinates,srcW,srcH)){
                    hasDesktop=true;
                    gdiSeeded=true;
                    pendingDirty=true;
                    pendingDesktopDirty=true;
                    recovery.received(now());
                    fprintf(stderr,"capture_seed=gdi_timeout %dx%d\n",srcW,srcH);
                    fflush(stderr);
                }
            }
            if(!hasDesktop&&recovery.stalled(now())){
                fprintf(stderr,"AcquireNextFrame wait_timeout stalled\n");
                fflush(stderr);
                if(!recovery.available())exit(5);
                recover=true;break;
            }

            if(!hasDesktop){
                if(zeroCopyHeld){heldFrameTex.Reset();dupl->ReleaseFrame();}
                continue;
            }
            double tNow=now();
            const bool due=pendingDirty&&tNow>=pace.dueAt(lastCapStart,pendingDesktopDirty?0.90:0.95);
            bool isIdleFire=!(force||change||count==0||cursorModeChanged||due)&&(tNow-lastCapStart>=idleInterval);
            bool shouldEncode=force||change||count==0||cursorModeChanged||due||isIdleFire;
            if(!shouldEncode){
                if(zeroCopyHeld){
                    // Keep latest frame cached if we skipped encoding this tick due to rate pacing.
                    d3dCtx->lock(d3dCtx->lock_ctx);
                    d3dCtx->device_context->CopyResource(compositor.desktopTex.Get(),directTex);
                    d3dCtx->unlock(d3dCtx->lock_ctx);
                    heldFrameTex.Reset();dupl->ReleaseFrame();
                }
                continue;
            }
            if(isIdleFire)++idleHits;

            if(expected&&(count==0||recovery.recheck(fps))&&!correctDisplayDevice(d3dCtx->device,localOutputIdx,expected,identity)){
                if(zeroCopyHeld){heldFrameTex.Reset();dupl->ReleaseFrame();}
                if(!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");exit(9);}
                recover=true;break;
            }

            double capStart=tNow;
            lastCapStart=tNow;
            pace.captured(tNow);
            pendingDirty=false;
            pendingDesktopDirty=false;
            cursorModeChanged=false;
            ID3D11Texture2D* srcForNv12=nullptr;
            if(zeroCopyHeld&&directTex){
                srcForNv12=directTex;
            }else{
                d3dCtx->lock(d3dCtx->lock_ctx);
                srcForNv12=localCursorActive
                    ?compositor.desktopTex.Get()
                    :compositor.composite(d3dCtx->device,d3dCtx->device_context);
                d3dCtx->unlock(d3dCtx->lock_ctx);
            }

            if(nativeActive){
                const bool firstPacket=(count==0)||change;
                if(change){
                    bool dynOk=nativeNvenc.reconfigureBitrate(rate);
                    fprintf(stderr,"rate_update=%s\n",dynOk?"native_dynamic":"reopen");
                    if(!dynOk){
                        d3dCtx->lock(d3dCtx->lock_ctx);
                        nativeActive=nativeNvenc.open(d3dCtx->device,d3dCtx->device_context,d3dCtx->video_device,d3dCtx->video_context,
                            encId,srcW,srcH,outW,outH,fps,rate,yuv444Req,tenBit,gameMode);
                        d3dCtx->unlock(d3dCtx->lock_ctx);
                        if(!nativeActive){nativeFailed=true;}
                    }
                }
                if(nativeActive){
                    bool nativeKey=false;
                    const bool wasZeroCopy=zeroCopyHeld;
                    bool reuseLast=isIdleFire&&!zeroCopyHeld&&localCursorActive&&nativeNvenc.hasValidInput&&!force&&!change&&!cursorModeChanged;
                    d3dCtx->lock(d3dCtx->lock_ctx);
                    double copyMs=0;
                    bool encOk=nativeNvenc.encode(d3dCtx->device,d3dCtx->device_context,d3dCtx->video_device,d3dCtx->video_context,
                        srcForNv12,uint64_t(count),force||forceNextIdr||count==0,nativeOut,nativeKey,
                        /*cacheInputView=*/!zeroCopyHeld,/*reuseLastInput=*/reuseLast);
                    if(!encOk&&wasZeroCopy){
                        // Zero-copy DXGI surface SRV can fail on some drivers; disable zero-copy permanently and retry via desktopTex.
                        zeroCopyDisabled=true;
                        d3dCtx->device_context->CopyResource(compositor.desktopTex.Get(),directTex);
                        fprintf(stderr,"zero_copy_dxgi=disabled reason=encode_failed\n");
                        fflush(stderr);
                        srcForNv12=compositor.desktopTex.Get();
                        encOk=nativeNvenc.encode(d3dCtx->device,d3dCtx->device_context,d3dCtx->video_device,d3dCtx->video_context,
                            srcForNv12,uint64_t(count),force||forceNextIdr||count==0,nativeOut,nativeKey,
                            /*cacheInputView=*/true,/*reuseLastInput=*/false);
                    }else if(zeroCopyHeld){
                        // Every frame: an IDR or bitrate change on a still screen is encoded from desktopTex.
                        const double copyBegin=trace?now():0;
                        d3dCtx->device_context->CopyResource(compositor.desktopTex.Get(),directTex);
                        if(trace)copyMs=(now()-copyBegin)*1000;
                    }
                    d3dCtx->unlock(d3dCtx->lock_ctx);
                    if(zeroCopyHeld){heldFrameTex.Reset();dupl->ReleaseFrame();zeroCopyHeld=false;}
                    if(encOk){
                        double encDone=now();
                        ++count;
                        uint32_t outSize=uint32_t(nativeOut.size());
                        if(outSize==0||outSize>8388608){
                            forceNextIdr=true;
                            fprintf(stderr,"native_nvenc_bad_size=%u\n",outSize);
                            continue;
                        }
                        if(nativeKey)forceNextIdr=false;
                        double ms=(encDone-capStart)*1000;
                        if(firstPacket){
                            fprintf(stderr,"gpu_nv12=%d kbps=%d bframes=0 generation=%d next_frame=%d yuv444=%d fps=%d\n",
                                nativeNvenc.yuv444?0:1,rate,epoch++,count,int(nativeNvenc.yuv444),effectiveFps);
                            fprintf(stderr,"capture_ready=%d frame=%d gap_ms=%.3f input=%dx%d output=%dx%d\n",
                                epoch-1,count,lastPacket?(encDone-lastPacket)*1000:0,srcW,srcH,outW,outH);
                        }
                        if(!emittedFirstFrame){
                            emittedFirstFrame=true;
                            fprintf(stderr,"first_frame_encoded=1 codec=%s size=%dx%d\n",encName,outW,outH);
                            fflush(stderr);
                        }
                        lastPacket=encDone;
                        sumMs+=ms;maxMs=std::max(maxMs,ms);
                        sumConvMs+=nativeNvenc.lastConvMs;
                        sumEncMs+=nativeNvenc.lastEncMs;
                        if(count>1){sumSteadyMs+=ms;++steadyCount;if(frameMs.size()<2048)frameMs.push_back(ms);}
                        if(nativeKey){++keys;lastKey=count;}
                        settle(encDone,outSize,nativeKey);
                        if(force)fprintf(stderr,"recovery_frame=%d key=%d\n",count,int(nativeKey));
                        if(trace)fprintf(stderr,"CAP %d %.7f %.7f conv=%.3f enc=%.3f bytes=%u copy=%.3f\n",count,capStart,encDone,nativeNvenc.lastConvMs,nativeNvenc.lastEncMs,outSize,copyMs);
                        if(!headerWritten){
                            if(fwrite(&encId,1,1,stdout)!=1)exit(7);
                            start=now();
                        }
                        if(fwrite(&outSize,4,1,stdout)!=1||fwrite(nativeOut.data(),outSize,1,stdout)!=1||fflush(stdout))exit(7);
                        tick.encoded(ms,(now()-encDone)*1000);
                        if(!headerWritten){
                            headerWritten=true;
                            if(cursorSyncEnabled){
                                cursorEmitter.emitActive();
                                pointer.start(outDesc.Monitor);
                                if(seenMouseUpdate){
                                    cursorEmitter.maybeEmit(compositor.visible,compositor.shapeInfo,compositor.shapeBytes,syncShapeDirty,srcW,srcH);
                                }
                            }
                        }
                        recovery.submitted(fps);
                        continue;
                    }
                    if(count==0){
                        nativeNvenc.close();
                        nativeActive=false;
                        nativeFailed=true;
                        fprintf(stderr,"native_nvenc=fallback reason=first_encode\n");
                    }else{
                        fprintf(stderr,"native_nvenc_reopen=1\n");
                        forceNextIdr=true;
                        d3dCtx->lock(d3dCtx->lock_ctx);
                        nativeActive=nativeNvenc.open(d3dCtx->device,d3dCtx->device_context,d3dCtx->video_device,d3dCtx->video_context,
                            encId,srcW,srcH,outW,outH,fps,rate,yuv444Req,tenBit,gameMode);
                        d3dCtx->unlock(d3dCtx->lock_ctx);
                        if(nativeActive){
                            continue;
                        }
                        nativeFailed=true;
                        fprintf(stderr,"native_nvenc=fallback reason=reopen_failed\n");
                    }
                }
            }
            if(zeroCopyHeld){
                d3dCtx->lock(d3dCtx->lock_ctx);
                d3dCtx->device_context->CopyResource(compositor.desktopTex.Get(),directTex);
                d3dCtx->unlock(d3dCtx->lock_ctx);
                heldFrameTex.Reset();dupl->ReleaseFrame();zeroCopyHeld=false;
                srcForNv12=compositor.desktopTex.Get();
            }

            if(!ffConverterOpened){
                converter.openDevice(hwDev,srcW,srcH,outW,outH,fps,tenBit);
                ffConverterOpened=true;
            }
            AVFrame* encFrame=converter.convertTexture(srcForNv12,0);
            const double converted=trace?now():0;
            const bool firstPacket=!c||change;
            encFrame->pts=count;
            encFrame->pict_type=force?AV_PICTURE_TYPE_I:AV_PICTURE_TYPE_NONE;
            auto configureRate=[&](){
                c->bit_rate=int64_t(rate)*1000;
                c->rc_max_rate=c->bit_rate;
                c->rc_buffer_size=std::max<int64_t>(int64_t(rate)*1500/fps,65536);
            };
            bool encoded=false;
            if(c&&change){
                if(dynamic&&!force&&count+1-lastKey<fps*10){
                    configureRate();
                    encoded=avcodec_send_frame(c,encFrame)>=0&&avcodec_receive_packet(c,packet)>=0&&
                            (packet->flags&AV_PKT_FLAG_KEY);
                    if(!encoded){av_packet_unref(packet);dynamic=false;}
                }
                fprintf(stderr,"rate_update=%s\n",encoded?"dynamic":"reopen");
                if(!encoded)avcodec_free_context(&c);
            }
            if(!c){
                c=openNvencEncoder(encoder,encName,converter.pool,outW,outH,fps,rate,true,tenBit);
                ratePace.opened(rate);
            }
            if(firstPacket){
                fprintf(stderr,"gpu_nv12=1 kbps=%d bframes=%d generation=%d next_frame=%d yuv444=0 fps=%d\n",
                    rate,c->max_b_frames,epoch++,count+1,effectiveFps);
            }
            if(!encoded){
                check(avcodec_send_frame(c,encFrame),"submit");
                check(avcodec_receive_packet(c,packet),"encode");
            }
            av_frame_free(&encFrame);
            double encDone=now();
            ++count;
            if(packet->size<=0||packet->size>8388608)exit(6);
            double ms=(encDone-capStart)*1000;
            if(firstPacket){
                if(!(packet->flags&AV_PKT_FLAG_KEY))exit(6);
                fprintf(stderr,"capture_ready=%d frame=%d gap_ms=%.3f input=%dx%d output=%dx%d\n",
                    epoch-1,count,lastPacket?(encDone-lastPacket)*1000:0,srcW,srcH,outW,outH);
            }
            lastPacket=encDone;
            sumMs+=ms;maxMs=std::max(maxMs,ms);
            if(packet->flags&AV_PKT_FLAG_KEY){++keys;lastKey=count;}
            settle(encDone,size_t(packet->size),packet->flags&AV_PKT_FLAG_KEY);
            if(force)fprintf(stderr,"recovery_frame=%d key=%d\n",count,int(bool(packet->flags&AV_PKT_FLAG_KEY)));
            if(trace)fprintf(stderr,"CAP %d %.7f %.7f converted=%.7f bytes=%d\n",count,capStart,encDone,converted,packet->size);
            if(!headerWritten){
                if(fwrite(&encId,1,1,stdout)!=1)exit(7);
                start=now();
                if(!emittedFirstFrame){
                    emittedFirstFrame=true;
                    fprintf(stderr,"first_frame_encoded=1 codec=%s size=%dx%d\n",encName,outW,outH);
                    fflush(stderr);
                }
            }
            if(fwrite(&packet->size,4,1,stdout)!=1||fwrite(packet->data,packet->size,1,stdout)!=1||fflush(stdout))exit(7);
            tick.encoded(ms,(now()-encDone)*1000);
            if(!headerWritten){
                headerWritten=true;
                if(cursorSyncEnabled){
                    cursorEmitter.emitActive();
                    pointer.start(outDesc.Monitor);
                    if(seenMouseUpdate){
                        cursorEmitter.maybeEmit(compositor.visible,compositor.shapeInfo,compositor.shapeBytes,syncShapeDirty,srcW,srcH);
                    }
                }
            }
            recovery.submitted(fps);
            av_packet_unref(packet);
        }
        avcodec_free_context(&c);
        if(recover){
            fprintf(stderr,"capture_restart=%d\n",recovery.retry());
            double t=now();
            if(t-lastRestart<1.0)Sleep(150);
            lastRestart=t;
        }
    }while(recover);

    av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
    if(count){
        double p50=0,p95=0;
        if(!frameMs.empty()){
            std::sort(frameMs.begin(),frameMs.end());
            p50=frameMs[frameMs.size()/2];
            p95=frameMs[std::min(frameMs.size()-1,(frameMs.size()*95)/100)];
        }
        double dur=std::max(0.001,now()-start);
        fprintf(stderr,"encoded=%d keyframes=%d cap_fps=%.2f encode_mean_ms=%.4f steady_mean_ms=%.4f conv_mean_ms=%.4f enc_mean_ms=%.4f encode_p50_ms=%.4f encode_p95_ms=%.4f encode_max_ms=%.4f desktop_hits=%d idle_hits=%d wait_timeouts=%d\n",
            count,keys,double(count)/dur,sumMs/count,steadyCount?sumSteadyMs/steadyCount:sumMs/count,
            sumConvMs/count,sumEncMs/count,p50,p95,maxMs,desktopHits,idleHits,waitTimeouts);
    }
    return 0;
}

int main(int argc,char** argv){
    enablePerMonitorDpiAwareness();
    if(argc==2&&!strcmp(argv[1],"--outputs"))return outputs();
    if(argc==2&&!strcmp(argv[1],"--adapter-luid"))return adapterLuid();
    if(argc==3&&!strcmp(argv[1],"--cover"))return cover(argv[2]);
    if(argc==3&&!strcmp(argv[1],"--quiet"))return quiet(argv[2]);
    SetPriorityClass(GetCurrentProcess(),HIGH_PRIORITY_CLASS);
    struct TimerPeriod {
        bool ok;
        TimerPeriod(){ ok = timeBeginPeriod(1) == TIMERR_NOERROR; }
        ~TimerPeriod(){ if(ok) timeEndPeriod(1); }
    } timer_period;
    if(argc!=7 || (strcmp(argv[1],"gfxcapture") && strcmp(argv[1],"ddagrab")))return 1;
    int fps=atoi(argv[4]),rate=atoi(argv[5]),limit=atoi(argv[6]);
    if(fps<10||fps>500||rate<500||rate>500000)return 1;
    unsigned char id=!strcmp(argv[3],"h264_nvenc")?1:!strcmp(argv[3],"hevc_nvenc")?2:!strcmp(argv[3],"av1_nvenc")?3:0;
    if(!id)return 1;
    _setmode(_fileno(stdout),_O_BINARY);
    if(!channel().empty())return id==1&&!strcmp(argv[1],"gfxcapture")?relay(limit):8;
    // Before any device exists.
    raiseGpuSchedulingPriority();
    gpu_power::prepare();

    const bool desktop=!strcmp(argv[1],"ddagrab");
    DisplayAwakeGuard awakeGuard(desktop);
    auto expected=_wgetenv(L"STREAM_EXPECT_DISPLAY"),identity=_wgetenv(L"STREAM_EXPECT_MONITOR");
    if(desktop&&(expected||identity)&&(!expected||!*expected||!identity||!*identity))return 9;
    const bool tenBit=(id!=1)&&getenv("STREAM_TEN")&&!strcmp(getenv("STREAM_TEN"),"1");
    auto control=GetStdHandle(STD_INPUT_HANDLE);
    const bool commands=control&&GetFileType(control)==FILE_TYPE_PIPE;
    auto encoder=avcodec_find_encoder_by_name(argv[3]);
    if(!encoder)return 2;

    const bool forceDdagrab=getenv("STREAM_CAPTURE_DDAGRAB")&&!strcmp(getenv("STREAM_CAPTURE_DDAGRAB"),"1");
    // One codec byte per stream, shared by every path that can write it.
    bool headerWritten=false,separateCursor=false;
    PointerFeed pointer;
    if(desktop&&!forceDdagrab){
        int rc=runDirectDxgi(argv[2],argv[3],encoder,fps,rate,limit,tenBit,expected,identity,control,commands,
                             headerWritten,separateCursor,pointer);
        if(rc!=100)return rc;
    }
    // This route takes over a session whose client already hears of the pointer.
    const bool pointerChannel=headerWritten&&separateCursor;
    ResolvedDxgiOutput screen{};

    unsigned selected=0;
    const bool convert=desktop||(getenv("STREAM_NV12")&&atoi(getenv("STREAM_NV12"))==1)||tenBit;
    const auto dynamicOption=getenv("STREAM_DYNAMIC_NVENC");
    bool dynamic=!dynamicOption||atoi(dynamicOption)!=0;
    int lastKey=0;
    CaptureRecovery recovery;
    int count=0,width=0,height=0,outW=0,outH=0,keys=0,epoch=0;
    double start=0,sumMs=0,maxMs=0,lastPacket=0,lastRestart=-1;
    bool trace=getenv("STREAM_TRACE")!=nullptr;
    int digits=-1,pendingRate=0;
    RatePace ratePace;
    bool recover=false;
    do{
    recover=false;
    std::string selector=argv[2];
    if(desktop&&expected){
        CaptureRoute route;
        if(outputs(&route,expected,identity)!=0||!route.resolve()){
            if(!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");return 9;}
            recovery.retry();Sleep(150);recover=true;continue;
        }
        selected=*route.resolve();
        selector=route.selector(fps);
        fprintf(stderr,"capture_output_index=%u\n",selected);
    }
    if(pointerChannel&&!findGlobalOutput(expected?selected:parseOutputIdx(argv[2]),screen))screen={};
    AVFilterGraph* graph=avfilter_graph_alloc();
    if(!graph)return 2;
    graph->nb_threads=1;
    auto src=avfilter_get_by_name(argv[1]),sink=avfilter_get_by_name("buffersink");
    if(!src||!sink)return 2;
    AVFilterContext *a=nullptr,*b=nullptr;
    auto setup=[&]()->int{
        int r=avfilter_graph_create_filter(&a,src,"capture",selector.c_str(),nullptr,graph);
        if(r<0)return r;
        r=avfilter_graph_create_filter(&b,sink,"out",nullptr,nullptr,graph);
        if(r<0)return r;
        r=avfilter_link(a,0,b,0);
        if(r<0)return r;
        return avfilter_graph_config(graph,nullptr);
    };
    int init=setup();
    if(init<0&&desktop&&recovery.available()){
        recovery.retry();avfilter_graph_free(&graph);Sleep(150);recover=true;continue;
    }
    check(init,"capture graph");
    auto frame=av_frame_alloc();
    auto packet=av_packet_alloc();
    if(!frame||!packet)return 2;
    AVCodecContext* c=nullptr;
    Nv12 converter;
    bool fresh=true;
    recovery.begin(now());
    while(!count||!limit||now()-start<limit){
        if(pointerChannel&&count&&screen.desc.Monitor)pointer.poll(screen.desc);
        int received=av_buffersink_get_frame(b,frame);
        if(received==AVERROR(EAGAIN)){
            if(desktop&&recovery.stalled(now())){
                if(!recovery.available())return 5;
                recover=true;break;
            }
            Sleep(1);continue;
        }
        if(received<0&&desktop&&recovery.available()){recover=true;break;}
        check(received,"frame");
        double capture=now();
        recovery.received(capture);
        bool force=false;
        bool dummyPendingCursor=false,dummyLocalCursor=false,dummyCursorChanged=false;
        pollStdinCommands(control,commands,rate,digits,pendingRate,force,recover,recovery.available(),
            false,dummyPendingCursor,dummyLocalCursor,dummyCursorChanged);
        if(recover)break;
        bool change=ratePace.due(rate,now(),false);

        if(convert){
            if(!frame->hw_frames_ctx||frame->format!=AV_PIX_FMT_D3D11)return 3;
            if(desktop&&expected&&(fresh||recovery.recheck(fps))&&!correctDisplay(frame,selected,expected,identity)){
                if(!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");return 9;}
                recover=true;break;
            }
            if(fresh){
                auto hw=(AVHWFramesContext*)frame->hw_frames_ctx->data;
                auto ctx=(AVD3D11VADeviceContext*)hw->device_ctx->hwctx;
                setGpuRealtimePriority(ctx->device);
                int tgtW=0,tgtH=0;
                computeTargetSize(frame->width,frame->height,tgtW,tgtH);
                if(!width){width=frame->width;height=frame->height;outW=tgtW;outH=tgtH;}
                fprintf(stderr,"capture_mode=ddagrab source_size=%dx%d target_size=%dx%d\n",frame->width,frame->height,outW,outH);
                converter.open(frame,outW,outH,fps,tenBit);
            }
            if(frame->width!=converter.w||frame->height!=converter.h){
                if(!recovery.available())return 5;
                recover=true;break;
            }
            converter.convert(frame);
        }
        const double converted=trace?now():0;
        const bool firstPacket=!c||change;
        frame->pts=count;
        frame->pict_type=force?AV_PICTURE_TYPE_I:AV_PICTURE_TYPE_NONE;
        auto configureRate=[&](){
            c->bit_rate=int64_t(rate)*1000;
            c->rc_max_rate=c->bit_rate;
            c->rc_buffer_size=std::max<int64_t>(int64_t(rate)*1500/fps,65536);
        };
        bool encoded=false;
        if(c&&change){
            if(dynamic&&!force&&count+1-lastKey<fps*10&&
               frame->width==c->width&&frame->height==c->height){
                configureRate();
                encoded=avcodec_send_frame(c,frame)>=0&&avcodec_receive_packet(c,packet)>=0&&
                        (packet->flags&AV_PKT_FLAG_KEY);
                if(!encoded){
                    av_packet_unref(packet);
                    dynamic=false;
                }
            }
            fprintf(stderr,"rate_update=%s\n",encoded?"dynamic":"reopen");
            if(!encoded)avcodec_free_context(&c);
        }
        if(!c){
            if(!width){width=frame->width;height=frame->height;outW=width;outH=height;}
            c=openNvencEncoder(encoder,argv[3],frame->hw_frames_ctx,frame->width,frame->height,fps,rate,convert,tenBit,headerWritten);
            ratePace.opened(rate);
            fresh=false;
        }
        if(firstPacket){
            fprintf(stderr,"gpu_nv12=%d kbps=%d bframes=%d generation=%d next_frame=%d yuv444=0 fps=%d\n",
                int(convert),rate,c->max_b_frames,epoch++,count+1,fps);
        }
        if(frame->width!=c->width||frame->height!=c->height){
            if(desktop&&recovery.available()){recover=true;break;}
            return 5;
        }
        if(!encoded){
            check(avcodec_send_frame(c,frame),"submit");
            check(avcodec_receive_packet(c,packet),"encode");
        }
        av_frame_unref(frame);
        ++count;
        if(packet->size<=0||packet->size>8388608)return 6;
        double ready=now();
        double ms=(ready-capture)*1000;
        if(firstPacket){
            if(!(packet->flags&AV_PKT_FLAG_KEY))return 6;
            fprintf(stderr,"capture_ready=%d frame=%d gap_ms=%.3f input=%dx%d output=%dx%d\n",
                epoch-1,count,lastPacket?(ready-lastPacket)*1000:0,
                convert?converter.w:width,convert?converter.h:height,outW,outH);
        }
        lastPacket=ready;
        sumMs+=ms;maxMs=std::max(maxMs,ms);
        if(packet->flags&AV_PKT_FLAG_KEY){++keys;lastKey=count;}
        if(force)fprintf(stderr,"recovery_frame=%d key=%d\n",count,int(bool(packet->flags&AV_PKT_FLAG_KEY)));
        if(trace)fprintf(stderr,"CAP %d %.7f %.7f converted=%.7f bytes=%d\n",count,capture,ready,converted,packet->size);
        if(!headerWritten){
            if(fwrite(&id,1,1,stdout)!=1)return 7;
            headerWritten=true;
        }
        if(count==1)start=now();
        if(fwrite(&packet->size,4,1,stdout)!=1||fwrite(packet->data,packet->size,1,stdout)!=1||fflush(stdout))return 7;
        // ddagrab draws the pointer into the picture: hide the client's copy once that keyframe is out.
        if(pointerChannel&&count==1)CursorSyncEmitter{}.emitHide();
        recovery.submitted(fps);
        av_packet_unref(packet);
    }
    av_packet_free(&packet);av_frame_free(&frame);avcodec_free_context(&c);
    avfilter_graph_free(&graph);
    if(recover){
        fprintf(stderr,"capture_restart=%d\n",recovery.retry());
        double t=now();
        if(t-lastRestart<1.0)Sleep(150);
        lastRestart=t;
    }
    }while(recover);
    if(count)fprintf(stderr,"encoded=%d keyframes=%d encode_mean_ms=%.4f encode_max_ms=%.4f\n",count,keys,sumMs/count,maxMs);
    return 0;
}
