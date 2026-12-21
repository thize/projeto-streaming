// Child process for the Windows host. No pixel readback or container.
#define NOMINMAX
#include "engine_pipe.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <chrono>
#include <algorithm>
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
#include "capture_route.h"
#include "nv12.h"
#include "curtain.h"
#include <mmsystem.h>
#pragma comment(lib,"gdi32.lib")
#pragma comment(lib,"dxgi.lib")
#pragma comment(lib,"winmm.lib")
using Microsoft::WRL::ComPtr;
// DDA uses the default D3D11 adapter. Never assume GDI display order is DXGI order.
static int outputs(CaptureRoute* route=nullptr,const wchar_t* name=nullptr,const wchar_t* identity=nullptr){
    ComPtr<IDXGIFactory1> factory;
    ComPtr<IDXGIAdapter1> adapter;
    if(FAILED(CreateDXGIFactory1(IID_PPV_ARGS(&factory)))||
       FAILED(factory->EnumAdapters1(0,&adapter)))return 9;
    for(UINT i=0;i<32;++i){
        ComPtr<IDXGIOutput> output;
        HRESULT hr=adapter->EnumOutputs(i,&output);
        if(hr==DXGI_ERROR_NOT_FOUND)break;
        DXGI_OUTPUT_DESC desc{};
        if(FAILED(hr)||FAILED(output->GetDesc(&desc)))return 9;
        if(!desc.AttachedToDesktop)continue;
        if(!route){printf("%u %ls\n",i,desc.DeviceName);continue;}
        if(_wcsicmp(desc.DeviceName,name))continue;
        DISPLAY_DEVICEW monitor{};monitor.cb=sizeof monitor;
        bool same=EnumDisplayDevicesW(name,0,&monitor,EDD_GET_DEVICE_INTERFACE_NAME)&&
                  !_wcsicmp(monitor.DeviceID,identity);
        route->consider(i,true,true,same);
    }
    return 0;
}
static bool correctDisplay(AVFrame* frame,UINT index,const wchar_t* name,const wchar_t* identity){
    auto hw=(AVHWFramesContext*)frame->hw_frames_ctx->data;
    auto ctx=(AVD3D11VADeviceContext*)hw->device_ctx->hwctx;
    ComPtr<IDXGIDevice> device;
    ComPtr<IDXGIAdapter> adapter;
    ComPtr<IDXGIOutput> output;
    DXGI_OUTPUT_DESC desc{};
    DISPLAY_DEVICEW monitor{};monitor.cb=sizeof monitor;
    return SUCCEEDED(ctx->device->QueryInterface(IID_PPV_ARGS(&device)))&&
        SUCCEEDED(device->GetAdapter(&adapter))&&SUCCEEDED(adapter->EnumOutputs(index,&output))&&
        SUCCEEDED(output->GetDesc(&desc))&&desc.AttachedToDesktop&&
        !_wcsicmp(desc.DeviceName,name)&&EnumDisplayDevicesW(name,0,&monitor,EDD_GET_DEVICE_INTERFACE_NAME)&&
        !_wcsicmp(monitor.DeviceID,identity);
}
using Clock=std::chrono::steady_clock;
static double now(){return std::chrono::duration<double>(Clock::now().time_since_epoch()).count();}
int main(int argc,char** argv){
    if(argc==2&&!strcmp(argv[1],"--outputs"))return outputs();
    if(argc==3&&!strcmp(argv[1],"--cover"))return cover(argv[2]);
    struct TimerPeriod {
        bool ok;
        TimerPeriod(){ ok = timeBeginPeriod(1) == TIMERR_NOERROR; }
        ~TimerPeriod(){ if(ok) timeEndPeriod(1); }
    } timer_period;
    if(argc!=7 || (strcmp(argv[1],"gfxcapture") && strcmp(argv[1],"ddagrab")))return 1;
    int fps=atoi(argv[4]),rate=atoi(argv[5]),limit=atoi(argv[6]);
    if(fps<15||fps>144||rate<500||rate>100000)return 1;
    unsigned char id=!strcmp(argv[3],"h264_nvenc")?1:!strcmp(argv[3],"hevc_nvenc")?2:!strcmp(argv[3],"av1_nvenc")?3:0;
    if(!id)return 1;
    _setmode(_fileno(stdout),_O_BINARY);
    if(!channel().empty())return id==1&&!strcmp(argv[1],"gfxcapture")?relay(limit):8;

    const bool desktop=!strcmp(argv[1],"ddagrab");
    auto expected=_wgetenv(L"STREAM_EXPECT_DISPLAY"),identity=_wgetenv(L"STREAM_EXPECT_MONITOR");
    unsigned selected=0;
    if(desktop&&(expected||identity)&&(!expected||!*expected||!identity||!*identity))return 9;
    const bool convert=desktop||(getenv("STREAM_NV12")&&atoi(getenv("STREAM_NV12"))==1);
    const auto dynamicOption=getenv("STREAM_DYNAMIC_NVENC");
    bool dynamic=!dynamicOption||atoi(dynamicOption)!=0;
    int lastKey=0;
    CaptureRecovery recovery;
    int count=0,width=0,height=0,keys=0,epoch=0;
    double start=0,sumMs=0,maxMs=0,lastPacket=0,lastRestart=-1;
    auto control=GetStdHandle(STD_INPUT_HANDLE);
    const bool commands=control&&GetFileType(control)==FILE_TYPE_PIPE;
    bool trace=getenv("STREAM_TRACE")!=nullptr;
    // Pipe reads can split a bitrate instruction across frame boundaries.
    int digits=-1,pendingRate=0;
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
    auto encoder=avcodec_find_encoder_by_name(argv[3]);
    if(!encoder||!frame||!packet)return 2;
    AVCodecContext* c=nullptr;
    Nv12 converter;
    bool fresh=true;
    recovery.begin(now());
    while(!count||!limit||now()-start<limit){
        int received=av_buffersink_get_frame(b,frame);
        if(received==AVERROR(EAGAIN)){
            // A live DDA graph duplicates idle frames. A prolonged absence
            // of any frame can mean the display is changing modes.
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
        DWORD queued=0;
        bool force=false,change=false;
        if(commands&&PeekNamedPipe(control,nullptr,0,nullptr,&queued,nullptr)&&queued){
            char cmd[16];DWORD size=0;
            if(ReadFile(control,cmd,std::min<DWORD>(queued,sizeof(cmd)),&size,nullptr)){
                int requested=rate;
                for(DWORD j=0;j<size;++j){
                    const char ch=cmd[j];
                    if(ch=='B'){digits=0;pendingRate=0;continue;}
                    if(digits>=0&&digits<6&&ch>='0'&&ch<='9'){
                        pendingRate=pendingRate*10+ch-'0';++digits;continue;
                    }
                    if(ch=='\n'&&digits==6&&pendingRate>=500&&pendingRate<=100000)
                        requested=pendingRate;
                    if(ch=='I')force=true;
                    if(ch=='R'&&recovery.available())recover=true;
                    digits=-1;
                }
                change=requested!=rate;
                rate=requested;
                if(recover)break;
            }
        }

        if(convert){
            if(!frame->hw_frames_ctx||frame->format!=AV_PIX_FMT_D3D11)return 3;
            if(desktop&&expected&&(fresh||recovery.recheck(fps))&&!correctDisplay(frame,selected,expected,identity)){
                // Topology changed between enumeration and frame delivery.
                // Never convert or submit a frame from an unconfirmed output.
                if(!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");return 9;}
                recover=true;break;
            }
            if(fresh){
                fprintf(stderr,"source_size=%dx%d\n",frame->width,frame->height);
                converter.open(frame,width?width:frame->width,height?height:frame->height,fps);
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
            c->bit_rate=rate*1000;
            c->rc_max_rate=c->bit_rate;
            c->rc_buffer_size=rate*2000/fps;
        };
        bool encoded=false;
        if(c&&change){
            // FFmpeg NVENC resets the GOP on dynamic RC changes. Only use
            // an unexpected keyframe as confirmation. Never count a scheduled
            // keyframe or an explicit IDR request as a positive response.
            if(dynamic&&!force&&count+1-lastKey<fps&&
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
            // Keep the input frame and retry it on a new encoder when the
            // driver ignores reconfiguration or returns an error.
            if(!encoded)avcodec_free_context(&c);
        }
        if(!c){
            c=avcodec_alloc_context3(encoder);
            if(!c)return 2;
            auto hw=frame->hw_frames_ctx?(AVHWFramesContext*)frame->hw_frames_ctx->data:nullptr;
            if(convert&&(!hw||hw->sw_format!=AV_PIX_FMT_NV12))return 3;
            if(!width){width=frame->width;height=frame->height;}
            if(frame->width!=width||frame->height!=height)return 5;
            if(!frame->hw_frames_ctx||frame->format!=AV_PIX_FMT_D3D11)return 3;
            c->hw_frames_ctx=av_buffer_ref(frame->hw_frames_ctx);
            if(!c->hw_frames_ctx)return 2;
            c->width=frame->width;c->height=frame->height;
            c->pix_fmt=AV_PIX_FMT_D3D11;
            if(convert){c->colorspace=AVCOL_SPC_BT709;c->color_range=AVCOL_RANGE_MPEG;}
            c->time_base={1,fps};c->framerate={fps,1};
            configureRate();
            c->gop_size=fps;c->max_b_frames=0;
            AVDictionary* opts=nullptr;
            av_dict_set(&opts,"preset","p2",0);av_dict_set(&opts,"tune","ull",0);
            av_dict_set(&opts,"rc","cbr",0);av_dict_set(&opts,"zerolatency","1",0);
            av_dict_set(&opts,"delay","0",0);av_dict_set(&opts,"surfaces","4",0);
            av_dict_set(&opts,"rc-lookahead","0",0);
            av_dict_set(&opts,"forced-idr","1",0);
            check(avcodec_open2(c,encoder,&opts),"encoder");
            if(av_dict_count(opts))return 4;
            fprintf(stderr,"RAW1 %s %dx%d\n",argv[3],c->width,c->height);
            fresh=false;
        }
        if(firstPacket){
            fprintf(stderr,"gpu_nv12=%d kbps=%d bframes=%d generation=%d next_frame=%d\n",int(convert),rate,c->max_b_frames,epoch++,count+1);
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
                convert?converter.w:width,convert?converter.h:height,width,height);
        }
        lastPacket=ready;
        sumMs+=ms;maxMs=std::max(maxMs,ms);
        if(packet->flags&AV_PKT_FLAG_KEY){++keys;lastKey=count;}
        if(force)fprintf(stderr,"recovery_frame=%d key=%d\n",count,int(bool(packet->flags&AV_PKT_FLAG_KEY)));
        if(trace)fprintf(stderr,"CAP %d %.7f %.7f converted=%.7f bytes=%d\n",count,capture,ready,converted,packet->size);
        if(count==1){
            if(fwrite(&id,1,1,stdout)!=1)return 7;
            start=now();
        }
        if(fwrite(&packet->size,4,1,stdout)!=1||fwrite(packet->data,packet->size,1,stdout)!=1||fflush(stdout))return 7;
        recovery.submitted(fps);
        av_packet_unref(packet);
    }
    av_packet_free(&packet);av_frame_free(&frame);avcodec_free_context(&c);
    avfilter_graph_free(&graph);
    if(recover){
        // Try immediately once. Repeated losses still back off to avoid busy loops.
        fprintf(stderr,"capture_restart=%d\n",recovery.retry());
        double t=now();
        if(t-lastRestart<1.0)Sleep(150);
        lastRestart=t;
    }
    }while(recover);
    if(count)fprintf(stderr,"encoded=%d keyframes=%d encode_mean_ms=%.4f encode_max_ms=%.4f\n",count,keys,sumMs/count,maxMs);
    return 0;
}




