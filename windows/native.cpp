// Native video bridge for the isolated Rust player process (Windows x64).
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <mmsystem.h>
#include <dxgi1_5.h>
#include <d3d11.h>
#include <d3dcompiler.h>
#include <wrl/client.h>
#pragma comment(lib,"winmm.lib")
#include <atomic>
#include <algorithm>
#include <cmath>
#include <chrono>
#include <mutex>
#include <condition_variable>
#include <thread>
#include <vector>
#include <cstdio>
#include <cstring>
#include <stdexcept>
#include <fcntl.h>
#include <io.h>
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/hwcontext_d3d11va.h>
}
using Microsoft::WRL::ComPtr;
using Clock=std::chrono::steady_clock;
#include "metrics.h"
#include "player_input.h"

static void check(HRESULT hr,const char *where){
    if(FAILED(hr)){fprintf(stderr,"%s %08lx\n",where,hr);throw std::runtime_error(where);}
}
#define DX(call) check((call),#call)
#ifdef STREAM_DXGI_LAB
#include "dxgi_lab.h"
#endif
static void avcheck(int rc,const char* where){
    if(rc<0){char msg[160]{};av_strerror(rc,msg,sizeof(msg));fprintf(stderr,"%s: %s\n",where,msg);throw std::runtime_error(where);}
}
static bool isSwYuvFormat(int fmt){
    return fmt==AV_PIX_FMT_YUV444P||fmt==AV_PIX_FMT_YUVJ444P||
           fmt==AV_PIX_FMT_YUV420P||fmt==AV_PIX_FMT_YUVJ420P||
           fmt==AV_PIX_FMT_NV12;
}
static const char* swYuvName(int fmt){
    switch(fmt){
        case AV_PIX_FMT_YUV444P:
        case AV_PIX_FMT_YUVJ444P: return "yuv444p";
        case AV_PIX_FMT_YUV420P:
        case AV_PIX_FMT_YUVJ420P: return "yuv420p";
        case AV_PIX_FMT_NV12: return "nv12";
        default: return "unknown";
    }
}
static AVPixelFormat format(AVCodecContext*,const AVPixelFormat *p){
    for(const AVPixelFormat *q=p;*q!=AV_PIX_FMT_NONE;q++)
        if(*q==AV_PIX_FMT_D3D11)return *q;
    for(const AVPixelFormat *q=p;*q!=AV_PIX_FMT_NONE;q++)
        if(isSwYuvFormat(*q))return *q;
    return AV_PIX_FMT_NONE;
}
struct Input {
    AVFormatContext* file=nullptr;
    AVBufferRef *device=nullptr;
    AVCodecContext *codec=nullptr;
    AVPacket *packet=av_packet_alloc();
    int video=-1;
    std::atomic<int> codecId{0};
    bool raw=false;
    int64_t sequence=0;
    bool trace=getenv("STREAM_TRACE")!=nullptr;
    bool exact(void* p,int size){
        int offset=0;
        while(offset<size){
            int n=_read(0,(char*)p+offset,size-offset);
            if(n==0&&!offset)return false;
            if(n<=0)throw std::runtime_error("truncated RAW1");
            offset+=n;
        }
        return true;
    }
    int readPacket(){
        if(!raw)return av_read_frame(file,packet);
        unsigned n=0;
        if(!exact(&n,4))return AVERROR_EOF;
        if(!n||n>8388608)return AVERROR_INVALIDDATA;
        avcheck(av_new_packet(packet,n),"RAW1 allocation");
        if(!exact(packet->data,n))return AVERROR_INVALIDDATA;
        packet->stream_index=0;
        packet->pts=++sequence;
        if(trace)fprintf(stderr,"RX %lld %.7f\n",(long long)sequence,std::chrono::duration<double>(Clock::now().time_since_epoch()).count());
        return 0;
    }
    void open(bool mkv){
        if(!packet)throw std::bad_alloc();
        const AVCodec* decoder=nullptr;
        raw=getenv("STREAM_RAW_INPUT")!=nullptr;
        // Initialize the GPU while the sender is still preparing the stream.
        avcheck(av_hwdevice_ctx_create(&device,AV_HWDEVICE_TYPE_D3D11VA,nullptr,nullptr,0),"D3D11VA");
        if(getenv("STREAM_READY_PIPE") && _write(1,"R",1)!=1)
            throw std::runtime_error("video readiness");
        if(raw){
            unsigned char id=0;
            if(!exact(&id,1)||id<1||id>3)throw std::runtime_error("RAW1 codec");
            video=0;
            decoder=id==3?avcodec_find_decoder_by_name("av1"):avcodec_find_decoder(id==1?AV_CODEC_ID_H264:AV_CODEC_ID_HEVC);
            if(!decoder)throw std::runtime_error("RAW1 decoder");
            codecId.store(id==3?AV_CODEC_ID_AV1:(id==1?AV_CODEC_ID_H264:AV_CODEC_ID_HEVC),std::memory_order_relaxed);
            codec=avcodec_alloc_context3(decoder);
            if(!codec)throw std::bad_alloc();
        }else{
        AVDictionary* opts=nullptr;
        av_dict_set(&opts,"protocol_whitelist","pipe",0);
        const char* directEnv=getenv("STREAM_DIRECT_TS");
        const bool direct=!mkv && directEnv && !std::strcmp(directEnv,"1");
        if(direct)fprintf(stderr,"direct_ts=1\n");
        av_dict_set(&opts,"probesize",direct?"4096":"65536",0);
        const bool quick=!mkv&&!getenv("STREAM_FULL_PROBE");
        av_dict_set(&opts,"analyzeduration",direct||quick?"1":"100000",0);
        if(quick)av_dict_set(&opts,"fpsprobesize","0",0);
        int result=avformat_open_input(&file,"pipe:0",av_find_input_format(mkv?"matroska":"mpegts"),&opts);
        av_dict_free(&opts);avcheck(result,"open");
        // RAU1 carries one complete H.264 access unit per PES on an ordered stream.
        if(direct)file->flags|=AVFMT_FLAG_NOPARSE|AVFMT_FLAG_NOFILLIN;
        avcheck(avformat_find_stream_info(file,nullptr),"stream info");
        video=av_find_best_stream(file,AVMEDIA_TYPE_VIDEO,-1,-1,&decoder,0);
        avcheck(video,"find video");
        auto params=file->streams[video]->codecpar;
        if(params->codec_id!=AV_CODEC_ID_H264&&params->codec_id!=AV_CODEC_ID_HEVC&&params->codec_id!=AV_CODEC_ID_AV1)
            throw std::runtime_error("unsupported codec");
        codecId.store(params->codec_id,std::memory_order_relaxed);
        if(params->codec_id==AV_CODEC_ID_AV1)decoder=avcodec_find_decoder_by_name("av1");
        if(!decoder)throw std::runtime_error("decoder missing");
        codec=avcodec_alloc_context3(decoder);
        if(!codec)throw std::bad_alloc();
        avcheck(avcodec_parameters_to_context(codec,params),"params");
        }

        codec->hw_device_ctx=av_buffer_ref(device);
        if(!codec->hw_device_ctx)throw std::bad_alloc();
        codec->get_format=format;
        codec->thread_count=1;
        codec->max_pixels=8192LL*4320;
        codec->flags|=AV_CODEC_FLAG_LOW_DELAY;
        codec->extra_hw_frames=3;
        avcheck(avcodec_open2(codec,decoder,nullptr),"decoder");
    }
    ~Input(){
        av_packet_free(&packet);avcodec_free_context(&codec);
        avformat_close_input(&file);av_buffer_unref(&device);
    }
};

struct Mailbox {
    std::mutex lock;
    std::condition_variable wake;
    HANDLE frameEvent=CreateEventW(nullptr,FALSE,FALSE,nullptr);
    unsigned firstSecondDrops=0;
    Clock::time_point origin=Clock::now();
    AVFrame* latest=nullptr;
    Clock::time_point ready;
    std::atomic_bool done=false,failed=false;
    unsigned decoded=0;
    std::atomic<unsigned> drops{0};
    void put(AVFrame* f){
        std::lock_guard guard(lock);
        if(latest){av_frame_free(&latest);++drops;if(Clock::now()-origin<std::chrono::seconds(1))++firstSecondDrops;}
        latest=f;ready=Clock::now();++decoded;wake.notify_one();
        if(frameEvent)SetEvent(frameEvent);
    }
    void finish(){
        std::lock_guard guard(lock);
        done=true;wake.notify_one();
        if(frameEvent)SetEvent(frameEvent);
    }
    AVFrame* tryTake(Clock::time_point& time){
        std::lock_guard guard(lock);
        auto f=latest;latest=nullptr;time=ready;return f;
    }
    AVFrame* take(Clock::time_point& time){
        std::unique_lock guard(lock);
        wake.wait_for(guard,std::chrono::milliseconds(15),[&]{return latest||done.load();});
        auto f=latest;latest=nullptr;time=ready;return f;
    }
    ~Mailbox(){
        av_frame_free(&latest);
        if(frameEvent)CloseHandle(frameEvent);
    }
};

static void decode(Input& input,Mailbox& box){
    try{
        input.open(getenv("STREAM_CONTAINER_MKV")!=nullptr);
        int sendErrs=0,recvErrs=0;
        for(;;){
            int rc=input.readPacket();
            bool eof=rc==AVERROR_EOF;
            if(!eof){
                avcheck(rc,"read packet");
                if(input.packet->stream_index!=input.video){av_packet_unref(input.packet);continue;}
            }
            auto start=Clock::now();
            rc=avcodec_send_packet(input.codec,eof?nullptr:input.packet);
            av_packet_unref(input.packet);
            if(rc<0&&rc!=AVERROR_EOF){
                if(++sendErrs<=5){
                    char msg[160]{};av_strerror(rc,msg,sizeof(msg));
                    fprintf(stderr,"decode transient submit: %s\n",msg);
                }
                continue;
            }
            sendErrs=0;
            for(;;){
                AVFrame* f=av_frame_alloc();
                if(!f)throw std::bad_alloc();
                rc=avcodec_receive_frame(input.codec,f);
                if(rc<0){
                    av_frame_free(&f);
                    if(rc==AVERROR(EAGAIN)||rc==AVERROR_EOF)break;
                    if(++recvErrs<=5){
                        char msg[160]{};av_strerror(rc,msg,sizeof(msg));
                        fprintf(stderr,"decode transient receive: %s\n",msg);
                    }
                    break;
                }
                recvErrs=0;
                if((f->format!=AV_PIX_FMT_D3D11&&!isSwYuvFormat(f->format))||f->width<=0||f->height<=0){
                    av_frame_free(&f);continue;
                }
                if(input.trace)fprintf(stderr,"DEC %lld %.7f\n",(long long)f->pts,std::chrono::duration<double>(Clock::now().time_since_epoch()).count());
                if(metrics.enabled||metrics.visible)metrics.recordDecode(start);
                box.put(f);
            }
            if(eof)break;
        }
    }catch(const std::exception& ex){fprintf(stderr,"decode: %s\n",ex.what());box.failed=true;}
    box.finish();
}
static void resizeActiveOutput();
static LRESULT CALLBACK windowProc(HWND h,UINT msg,WPARAM w,LPARAM l){
#ifdef STREAM_DXGI_LAB
    if(m2::lab.key(h,msg,w,l))return 0;
#endif
    if(msg==WM_SIZE&&w!=SIZE_MINIMIZED){
        resizeActiveOutput();
        return 0;
    }
    if(msg==WM_SETCURSOR && LOWORD(l)==HTCLIENT && controls.enabled && controls.focused &&
       !controls.pausedState.load(std::memory_order_acquire)){
        SetCursor(nullptr);
        return TRUE;
    }
    if(msg==WM_CTLCOLORSTATIC){
        if(auto br=metrics.colorStatic(reinterpret_cast<HDC>(w),reinterpret_cast<HWND>(l)))return br;
    }
    if(msg==WM_APP_DRAIN_KEYS){
        controls.drainHookKeys();
        return 0;
    }
    if(msg==WM_APP_LOCAL_ACTION){
        controls.drainHookKeys();
        controls.handleLocalAction(h,w);
        return 0;
    }
    if(!controls.desktop&&(msg==WM_KEYDOWN||msg==WM_SYSKEYDOWN)&&!(l&(1L<<30))&&
       (GetKeyState(VK_CONTROL)&0x8000)&&(GetKeyState(VK_SHIFT)&0x8000)&&(GetKeyState(VK_MENU)&0x8000)){
        if(w=='O'){metrics.toggle(h);return 0;}
        if(w=='X'||w=='F'){if(onFullscreenToggle)onFullscreenToggle(h);return 0;}
    }
    controls.event(h,msg,w,l);
    if(controls.desktop&&(msg==WM_SYSKEYDOWN||msg==WM_SYSKEYUP||msg==WM_SYSCHAR))return 0;
    if(msg==WM_CLOSE||(!controls.desktop&&msg==WM_KEYDOWN&&w==VK_ESCAPE)){PostQuitMessage(0);return 0;}
    return DefWindowProcW(h,msg,w,l);
}
struct Output;
static Output *gOutput=nullptr;
struct DeviceLock{
    AVD3D11VADeviceContext* d;
    explicit DeviceLock(AVD3D11VADeviceContext* p):d(p){d->lock(d->lock_ctx);}
    ~DeviceLock(){d->unlock(d->lock_ctx);}
};
struct SwYuvRenderer {
    struct alignas(16) Params {
        float fullRange;
        float bt709;
        float pad0;
        float pad1;
    };
    ComPtr<ID3D11VertexShader> vs;
    ComPtr<ID3D11PixelShader> psPlanar;
    ComPtr<ID3D11PixelShader> psNv12;
    ComPtr<ID3D11SamplerState> sampler;
    ComPtr<ID3D11Buffer> cbuf;
    ComPtr<ID3D11RenderTargetView> rtv;
    ComPtr<ID3D11Texture2D> texY,texU,texV;
    ComPtr<ID3D11ShaderResourceView> srvY,srvU,srvV;
    unsigned texW=0,texH=0;
    int texFmt=AV_PIX_FMT_NONE;
    bool shadersReady=false;

    void releaseTarget(){ rtv.Reset(); }

    void ensureShaders(ID3D11Device* dev){
        if(shadersReady)return;
        static const char* hlsl=
            "cbuffer Params : register(b0) { float fullRange; float bt709; float2 pad; };\n"
            "Texture2D<float> texY : register(t0);\n"
            "Texture2D<float> texU : register(t1);\n"
            "Texture2D<float> texV : register(t2);\n"
            "Texture2D<float2> texUV : register(t1);\n"
            "SamplerState smp : register(s0);\n"
            "struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };\n"
            "VSOut VSMain(uint id : SV_VertexID) {\n"
            "  VSOut o;\n"
            "  o.uv = float2((id << 1) & 2, id & 2);\n"
            "  o.pos = float4(o.uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);\n"
            "  return o;\n"
            "}\n"
            "float4 yuvToRgba(float y, float u, float v) {\n"
            "  float yy = lerp((y - 16.0/255.0) * (255.0/219.0), y, fullRange);\n"
            "  float cb = lerp((u - 128.0/255.0) * (255.0/224.0), u - 128.0/255.0, fullRange);\n"
            "  float cr = lerp((v - 128.0/255.0) * (255.0/224.0), v - 128.0/255.0, fullRange);\n"
            "  float3 rgb709 = float3(yy + 1.5748 * cr, yy - 0.187324 * cb - 0.468124 * cr, yy + 1.8556 * cb);\n"
            "  float3 rgb601 = float3(yy + 1.402 * cr, yy - 0.344136 * cb - 0.714136 * cr, yy + 1.772 * cb);\n"
            "  return float4(saturate(lerp(rgb601, rgb709, bt709)), 1.0);\n"
            "}\n"
            "float4 PSPlanar(VSOut i) : SV_Target {\n"
            "  return yuvToRgba(texY.Sample(smp, i.uv), texU.Sample(smp, i.uv), texV.Sample(smp, i.uv));\n"
            "}\n"
            "float4 PSNv12(VSOut i) : SV_Target {\n"
            "  float2 uv = texUV.Sample(smp, i.uv);\n"
            "  return yuvToRgba(texY.Sample(smp, i.uv), uv.x, uv.y);\n"
            "}\n";
        ComPtr<ID3DBlob> vsB,psPlanarB,psNv12B,err;
        DX(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"VSMain","vs_5_0",0,0,&vsB,&err));
        DX(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"PSPlanar","ps_5_0",0,0,&psPlanarB,&err));
        DX(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"PSNv12","ps_5_0",0,0,&psNv12B,&err));
        DX(dev->CreateVertexShader(vsB->GetBufferPointer(),vsB->GetBufferSize(),nullptr,&vs));
        DX(dev->CreatePixelShader(psPlanarB->GetBufferPointer(),psPlanarB->GetBufferSize(),nullptr,&psPlanar));
        DX(dev->CreatePixelShader(psNv12B->GetBufferPointer(),psNv12B->GetBufferSize(),nullptr,&psNv12));
        D3D11_SAMPLER_DESC sd{};
        sd.Filter=D3D11_FILTER_MIN_MAG_MIP_LINEAR;
        sd.AddressU=sd.AddressV=sd.AddressW=D3D11_TEXTURE_ADDRESS_CLAMP;
        sd.MaxLOD=D3D11_FLOAT32_MAX;
        DX(dev->CreateSamplerState(&sd,&sampler));
        D3D11_BUFFER_DESC bd{};
        bd.ByteWidth=sizeof(Params);
        bd.Usage=D3D11_USAGE_DYNAMIC;
        bd.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
        bd.CPUAccessFlags=D3D11_CPU_ACCESS_WRITE;
        DX(dev->CreateBuffer(&bd,nullptr,&cbuf));
        shadersReady=true;
    }

    static void makePlane(ID3D11Device* dev,unsigned w,unsigned h,DXGI_FORMAT fmt,
                          ComPtr<ID3D11Texture2D>& tex,ComPtr<ID3D11ShaderResourceView>& srv){
        D3D11_TEXTURE2D_DESC td{};
        td.Width=w;td.Height=h;td.MipLevels=1;td.ArraySize=1;
        td.Format=fmt;td.SampleDesc.Count=1;
        td.Usage=D3D11_USAGE_DYNAMIC;
        td.BindFlags=D3D11_BIND_SHADER_RESOURCE;
        td.CPUAccessFlags=D3D11_CPU_ACCESS_WRITE;
        DX(dev->CreateTexture2D(&td,nullptr,&tex));
        DX(dev->CreateShaderResourceView(tex.Get(),nullptr,&srv));
    }

    void ensureTextures(ID3D11Device* dev,unsigned w,unsigned h,int fmt){
        const bool is444=(fmt==AV_PIX_FMT_YUV444P||fmt==AV_PIX_FMT_YUVJ444P);
        const bool isNv12=(fmt==AV_PIX_FMT_NV12);
        const int normFmt=is444?AV_PIX_FMT_YUV444P:(isNv12?AV_PIX_FMT_NV12:AV_PIX_FMT_YUV420P);
        if(texW==w&&texH==h&&texFmt==normFmt&&texY&&srvY)return;
        srvY.Reset();srvU.Reset();srvV.Reset();
        texY.Reset();texU.Reset();texV.Reset();
        makePlane(dev,w,h,DXGI_FORMAT_R8_UNORM,texY,srvY);
        if(is444){
            makePlane(dev,w,h,DXGI_FORMAT_R8_UNORM,texU,srvU);
            makePlane(dev,w,h,DXGI_FORMAT_R8_UNORM,texV,srvV);
        }else if(isNv12){
            makePlane(dev,(w+1)/2,(h+1)/2,DXGI_FORMAT_R8G8_UNORM,texU,srvU);
        }else{
            makePlane(dev,(w+1)/2,(h+1)/2,DXGI_FORMAT_R8_UNORM,texU,srvU);
            makePlane(dev,(w+1)/2,(h+1)/2,DXGI_FORMAT_R8_UNORM,texV,srvV);
        }
        texW=w;texH=h;texFmt=normFmt;
    }

    static void uploadPlane(ID3D11DeviceContext* ctx,ID3D11Texture2D* tex,
                            const uint8_t* src,int stride,unsigned rowBytes,unsigned rows){
        D3D11_MAPPED_SUBRESOURCE map{};
        DX(ctx->Map(tex,0,D3D11_MAP_WRITE_DISCARD,0,&map));
        auto* dst=static_cast<uint8_t*>(map.pData);
        if(stride>=0&&unsigned(stride)==map.RowPitch&&rowBytes==map.RowPitch){
            memcpy(dst,src,size_t(rows)*rowBytes);
        }else{
            for(unsigned y=0;y<rows;++y){
                memcpy(dst+size_t(y)*map.RowPitch,src+intptr_t(y)*stride,rowBytes);
            }
        }
        ctx->Unmap(tex,0);
    }

    void render(ID3D11Device* dev,ID3D11DeviceContext* ctx,IDXGISwapChain2* swap,
                AVFrame* f,const RECT& dstRect){
        ensureShaders(dev);
        ensureTextures(dev,unsigned(f->width),unsigned(f->height),f->format);
        if(!rtv){
            ComPtr<ID3D11Texture2D> target;
            DX(swap->GetBuffer(0,IID_PPV_ARGS(&target)));
            DX(dev->CreateRenderTargetView(target.Get(),nullptr,&rtv));
        }
        const unsigned w=unsigned(f->width),h=unsigned(f->height);
        uploadPlane(ctx,texY.Get(),f->data[0],f->linesize[0],w,h);
        if(texFmt==AV_PIX_FMT_YUV444P){
            uploadPlane(ctx,texU.Get(),f->data[1],f->linesize[1],w,h);
            uploadPlane(ctx,texV.Get(),f->data[2],f->linesize[2],w,h);
        }else if(texFmt==AV_PIX_FMT_NV12){
            uploadPlane(ctx,texU.Get(),f->data[1],f->linesize[1],((w+1)/2)*2,(h+1)/2);
        }else{
            uploadPlane(ctx,texU.Get(),f->data[1],f->linesize[1],(w+1)/2,(h+1)/2);
            uploadPlane(ctx,texV.Get(),f->data[2],f->linesize[2],(w+1)/2,(h+1)/2);
        }
        const bool full=(f->color_range==AVCOL_RANGE_JPEG||f->format==AV_PIX_FMT_YUVJ444P||f->format==AV_PIX_FMT_YUVJ420P);
        const bool bt709=(f->colorspace==AVCOL_SPC_BT709||(f->colorspace==AVCOL_SPC_UNSPECIFIED&&h>=720));
        D3D11_MAPPED_SUBRESOURCE cmap{};
        DX(ctx->Map(cbuf.Get(),0,D3D11_MAP_WRITE_DISCARD,0,&cmap));
        Params p{full?1.f:0.f,bt709?1.f:0.f,0.f,0.f};
        memcpy(cmap.pData,&p,sizeof(p));
        ctx->Unmap(cbuf.Get(),0);

        const float black[4]={0.f,0.f,0.f,1.f};
        ID3D11RenderTargetView* outRtv=rtv.Get();
        ctx->ClearRenderTargetView(outRtv,black);
        ctx->OMSetBlendState(nullptr,nullptr,0xffffffff);
        ctx->OMSetRenderTargets(1,&outRtv,nullptr);
        ctx->IASetInputLayout(nullptr);
        ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        D3D11_VIEWPORT vp{};
        vp.TopLeftX=float(dstRect.left);
        vp.TopLeftY=float(dstRect.top);
        vp.Width=float(std::max<LONG>(1,dstRect.right-dstRect.left));
        vp.Height=float(std::max<LONG>(1,dstRect.bottom-dstRect.top));
        vp.MinDepth=0.f;vp.MaxDepth=1.f;
        ctx->RSSetViewports(1,&vp);
        ctx->VSSetShader(vs.Get(),nullptr,0);
        ctx->PSSetShader(texFmt==AV_PIX_FMT_NV12?psNv12.Get():psPlanar.Get(),nullptr,0);
        ID3D11Buffer* cbs[1]={cbuf.Get()};
        ctx->PSSetConstantBuffers(0,1,cbs);
        ID3D11SamplerState* smps[1]={sampler.Get()};
        ctx->PSSetSamplers(0,1,smps);
        ID3D11ShaderResourceView* srvs[3]={srvY.Get(),srvU.Get(),srvV.Get()};
        ctx->PSSetShaderResources(0,3,srvs);
        ctx->Draw(3,0);
        ID3D11ShaderResourceView* nullSrvs[3]={nullptr,nullptr,nullptr};
        ctx->PSSetShaderResources(0,3,nullSrvs);
        ID3D11RenderTargetView* nullRtv=nullptr;
        ctx->OMSetRenderTargets(1,&nullRtv,nullptr);
    }
};

struct Output{
    bool tearing=false;
    bool fullscreen=false;
    HWND hwnd=nullptr;
    HANDLE wait=nullptr;
    unsigned width=0,height=0;
    unsigned clientW=0,clientH=0;
    int codecId=0;
    UINT swapFlags=DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
    WINDOWPLACEMENT savedPlacement{sizeof(WINDOWPLACEMENT)};
    DWORD savedStyle=WS_OVERLAPPEDWINDOW;
    RECT dstRect{0,0,0,0};
    ComPtr<IDXGISwapChain2> swap;
    ComPtr<ID3D11VideoProcessorEnumerator> enumerator;
    ComPtr<ID3D11VideoProcessor> processor;
    ComPtr<ID3D11VideoProcessorOutputView> view;
    SwYuvRenderer swYuv;
    AVD3D11VADeviceContext *gpu=nullptr;
    int lastYuvMatrix=-1;
    int lastNominalRange=-1;
    static RECT computeVideoRect(unsigned viewW,unsigned viewH,unsigned vidW,unsigned vidH){
        if(!viewW||!viewH||!vidW||!vidH)return RECT{0,0,LONG(viewW),LONG(viewH)};
        double scale=std::min(double(viewW)/double(vidW),double(viewH)/double(vidH));
        LONG rw=std::max<LONG>(1,LONG(std::llround(double(vidW)*scale)));
        LONG rh=std::max<LONG>(1,LONG(std::llround(double(vidH)*scale)));
        LONG ox=(LONG(viewW)-rw)/2;
        LONG oy=(LONG(viewH)-rh)/2;
        return RECT{ox,oy,ox+rw,oy+rh};
    }
    void rebuildProcessorAndView(unsigned outW,unsigned outH){
        view.Reset();processor.Reset();enumerator.Reset();
        dstRect=computeVideoRect(outW,outH,width,height);
        clientW=outW;clientH=outH;
        D3D11_VIDEO_PROCESSOR_CONTENT_DESC content{};
        content.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
        content.InputWidth=width;content.InputHeight=height;
        content.OutputWidth=outW;content.OutputHeight=outH;
        content.InputFrameRate=content.OutputFrameRate={60,1};
        content.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
        DX(gpu->video_device->CreateVideoProcessorEnumerator(&content,&enumerator));
        DX(gpu->video_device->CreateVideoProcessor(enumerator.Get(),0,&processor));
        ComPtr<ID3D11Texture2D> target;
        DX(swap->GetBuffer(0,IID_PPV_ARGS(&target)));
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC ov{};ov.ViewDimension=D3D11_VPOV_DIMENSION_TEXTURE2D;
        DX(gpu->video_device->CreateVideoProcessorOutputView(target.Get(),enumerator.Get(),&ov,&view));
        RECT srcArea{0,0,LONG(width),LONG(height)};
        RECT tgtArea{0,0,LONG(outW),LONG(outH)};
        D3D11_VIDEO_COLOR bg{};bg.RGBA={0.f,0.f,0.f,1.f};
        gpu->video_context->VideoProcessorSetOutputBackgroundColor(processor.Get(),FALSE,&bg);
        gpu->video_context->VideoProcessorSetOutputTargetRect(processor.Get(),TRUE,&tgtArea);
        gpu->video_context->VideoProcessorSetStreamSourceRect(processor.Get(),0,TRUE,&srcArea);
        gpu->video_context->VideoProcessorSetStreamDestRect(processor.Get(),0,TRUE,&dstRect);
        gpu->video_context->VideoProcessorSetStreamAutoProcessingMode(processor.Get(),0,FALSE);
        lastYuvMatrix=-1;lastNominalRange=-1;
        controls.setVideoArea(dstRect);
    }
    void resizeToClient(){
        if(!hwnd||!swap||!gpu)return;
        RECT rc{};GetClientRect(hwnd,&rc);
        unsigned nw=rc.right>0?unsigned(rc.right):0;
        unsigned nh=rc.bottom>0?unsigned(rc.bottom):0;
        if(nw<2||nh<2||(nw==clientW&&nh==clientH))return;
        {
            DeviceLock guard(gpu);
            view.Reset();
            swYuv.releaseTarget();
            DX(swap->ResizeBuffers(2,nw,nh,DXGI_FORMAT_B8G8R8A8_UNORM,swapFlags));
            rebuildProcessorAndView(nw,nh);
        }
        if(controls.grabbed){
            RECT clip{};GetClientRect(hwnd,&clip);
            MapWindowPoints(hwnd,nullptr,reinterpret_cast<POINT*>(&clip),2);
            ClipCursor(&clip);
        }
    }
    void setFullscreen(bool on){
        if(!hwnd||on==fullscreen)return;
        if(on){
            savedStyle=DWORD(GetWindowLongPtrW(hwnd,GWL_STYLE));
            GetWindowPlacement(hwnd,&savedPlacement);
            MONITORINFO mi{sizeof(mi)};
            GetMonitorInfoW(MonitorFromWindow(hwnd,MONITOR_DEFAULTTONEAREST),&mi);
            SetWindowLongPtrW(hwnd,GWL_STYLE,(savedStyle&~WS_OVERLAPPEDWINDOW)|WS_POPUP|WS_VISIBLE);
            SetWindowPos(hwnd,HWND_TOP,mi.rcMonitor.left,mi.rcMonitor.top,
                mi.rcMonitor.right-mi.rcMonitor.left,mi.rcMonitor.bottom-mi.rcMonitor.top,
                SWP_NOOWNERZORDER|SWP_FRAMECHANGED);
            fullscreen=true;
        }else{
            SetWindowLongPtrW(hwnd,GWL_STYLE,savedStyle|WS_VISIBLE);
            SetWindowPlacement(hwnd,&savedPlacement);
            SetWindowPos(hwnd,nullptr,0,0,0,0,
                SWP_NOMOVE|SWP_NOSIZE|SWP_NOZORDER|SWP_NOOWNERZORDER|SWP_FRAMECHANGED);
            fullscreen=false;
        }
        controls.setFullscreen(hwnd,fullscreen);
        resizeToClient();
    }
    void init(AVBufferRef *device,AVFrame* frame,int codecId){
        width=frame->width;height=frame->height;this->codecId=codecId;
        gpu=(AVD3D11VADeviceContext*)((AVHWDeviceContext*)device->data)->hwctx;
        if(!gpu->video_device||!gpu->video_context)throw std::runtime_error("no video device");
        WNDCLASSW wc{};wc.lpfnWndProc=windowProc;wc.hInstance=GetModuleHandleW(nullptr);
        wc.lpszClassName=L"StreamD3D11";wc.hCursor=LoadCursor(nullptr,IDC_ARROW);
        RegisterClassW(&wc);
        MONITORINFO workInfo{sizeof(workInfo)};
        GetMonitorInfoW(MonitorFromPoint(POINT{0,0},MONITOR_DEFAULTTOPRIMARY),&workInfo);
        LONG maxW=std::max<LONG>(640,(workInfo.rcWork.right-workInfo.rcWork.left)-40);
        LONG maxH=std::max<LONG>(360,(workInfo.rcWork.bottom-workInfo.rcWork.top)-80);
        double fit=std::min({1.0,double(maxW)/double(width),double(maxH)/double(height)});
        LONG winClientW=std::max<LONG>(320,LONG(std::llround(double(width)*fit)));
        LONG winClientH=std::max<LONG>(180,LONG(std::llround(double(height)*fit)));
        DWORD style=WS_OVERLAPPEDWINDOW;
        RECT rect{0,0,winClientW,winClientH};
        AdjustWindowRect(&rect,style,FALSE);
        hwnd=CreateWindowW(wc.lpszClassName,L"Stream  •  D3D11",style,CW_USEDEFAULT,CW_USEDEFAULT,rect.right-rect.left,rect.bottom-rect.top,nullptr,nullptr,wc.hInstance,nullptr);
        if(!hwnd)throw std::runtime_error("window");
        savedStyle=style;
        GetWindowPlacement(hwnd,&savedPlacement);
        bool wantFs=(getenv("STREAM_FULLSCREEN")&&!strcmp(getenv("STREAM_FULLSCREEN"),"1"))||
                    (width==unsigned(GetSystemMetrics(SM_CXSCREEN))&&height==unsigned(GetSystemMetrics(SM_CYSCREEN)));
        if(wantFs){
            MONITORINFO mi{sizeof(mi)};
            GetMonitorInfoW(MonitorFromWindow(hwnd,MONITOR_DEFAULTTONEAREST),&mi);
            SetWindowLongPtrW(hwnd,GWL_STYLE,WS_POPUP);
            SetWindowPos(hwnd,HWND_TOP,mi.rcMonitor.left,mi.rcMonitor.top,
                mi.rcMonitor.right-mi.rcMonitor.left,mi.rcMonitor.bottom-mi.rcMonitor.top,
                SWP_NOOWNERZORDER|SWP_FRAMECHANGED);
            fullscreen=true;
        }
        RECT initClient{};GetClientRect(hwnd,&initClient);
        unsigned initW=initClient.right>1?unsigned(initClient.right):width;
        unsigned initH=initClient.bottom>1?unsigned(initClient.bottom):height;
        ComPtr<IDXGIDevice> dx;ComPtr<IDXGIAdapter> adapter;ComPtr<IDXGIFactory2> factory;
        DX(gpu->device->QueryInterface(IID_PPV_ARGS(&dx)));
        dx->SetGPUThreadPriority(7);
        DX(dx->GetAdapter(&adapter));DX(adapter->GetParent(IID_PPV_ARGS(&factory)));
        swapFlags=DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
        if(!getenv("STREAM_TEARING") || strcmp(getenv("STREAM_TEARING"),"0")!=0){
            ComPtr<IDXGIFactory5> f5;
            BOOL allow=FALSE;
            if(SUCCEEDED(factory.As(&f5)) && SUCCEEDED(f5->CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING,&allow,sizeof allow)) && allow){
                swapFlags|=DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING;
                tearing=true;
                fprintf(stderr,"tearing=1\n");
            }
        }
        DXGI_SWAP_CHAIN_DESC1 desc{};
        desc.Width=initW;desc.Height=initH;desc.Format=DXGI_FORMAT_B8G8R8A8_UNORM;desc.SampleDesc.Count=1;
        desc.BufferUsage=DXGI_USAGE_RENDER_TARGET_OUTPUT;desc.BufferCount=2;desc.SwapEffect=DXGI_SWAP_EFFECT_FLIP_DISCARD;
        desc.Flags=swapFlags;
        ComPtr<IDXGISwapChain1> first;
        DX(factory->CreateSwapChainForHwnd(gpu->device,hwnd,&desc,nullptr,nullptr,&first));
        DX(first.As(&swap));DX(swap->SetMaximumFrameLatency(1));wait=swap->GetFrameLatencyWaitableObject();
        factory->MakeWindowAssociation(hwnd,DXGI_MWA_NO_ALT_ENTER);
        {
            DeviceLock guard(gpu);
            rebuildProcessorAndView(initW,initH);
        }
        gOutput=this;
        onFullscreenToggle=[](HWND){if(gOutput)gOutput->setFullscreen(!gOutput->fullscreen);};
        ShowWindow(hwnd,metrics.enabled?SW_SHOWNOACTIVATE:SW_SHOW);
        metrics.setVideo(codecId,width,height);
        metrics.init(hwnd,adapter.Get());
        controls.setFullscreen(hwnd,fullscreen);
        controls.init(hwnd);
        RECT client{};GetClientRect(hwnd,&client);
        DEVMODEW display{};display.dmSize=sizeof(display);
        if(EnumDisplaySettingsW(nullptr,ENUM_CURRENT_SETTINGS,&display))
            fprintf(stderr,"display=%lux%lu refresh_hz=%lu\n",display.dmPelsWidth,display.dmPelsHeight,display.dmDisplayFrequency);
        if(frame->format==AV_PIX_FMT_D3D11){
            D3D11_TEXTURE2D_DESC td{};((ID3D11Texture2D*)frame->data[0])->GetDesc(&td);
            fprintf(stderr,"surface=d3d11va texture=%u video=%ux%u client=%ldx%ld fullscreen=%d flip=discard queue=1\n",td.Format,width,height,client.right,client.bottom,int(fullscreen));
        }else{
            fprintf(stderr,"surface=sw_%s video=%ux%u client=%ldx%ld fullscreen=%d flip=discard queue=1\n",swYuvName(frame->format),width,height,client.right,client.bottom,int(fullscreen));
        }
    }
    void show(AVFrame* f,bool vsync){
        auto start=Clock::now();
        if(width!=unsigned(f->width)||height!=unsigned(f->height)){
            width=unsigned(f->width);height=unsigned(f->height);
            DeviceLock guard(gpu);
            rebuildProcessorAndView(clientW,clientH);
            metrics.setVideo(codecId,width,height);
        }
        if(f->color_trc==AVCOL_TRC_SMPTE2084||f->color_trc==AVCOL_TRC_ARIB_STD_B67)throw std::runtime_error("HDR requires tone mapping");
        {
            DeviceLock guard(gpu);
            if(f->format==AV_PIX_FMT_D3D11){
                D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC iv{};iv.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
                iv.Texture2D.ArraySlice=(UINT)(uintptr_t)f->data[1];
                ComPtr<ID3D11VideoProcessorInputView> input;
                DX(gpu->video_device->CreateVideoProcessorInputView((ID3D11Texture2D*)f->data[0],enumerator.Get(),&iv,&input));
                int yuvMatrix=(f->colorspace==AVCOL_SPC_BT709||(f->colorspace==AVCOL_SPC_UNSPECIFIED&&height>=720))?1:0;
                int nominalRange=(f->color_range==AVCOL_RANGE_JPEG)?2:1;
                if(yuvMatrix!=lastYuvMatrix||nominalRange!=lastNominalRange){
                    D3D11_VIDEO_PROCESSOR_COLOR_SPACE color{};
                    color.YCbCr_Matrix=yuvMatrix;
                    color.Nominal_Range=nominalRange;
                    gpu->video_context->VideoProcessorSetStreamColorSpace(processor.Get(),0,&color);
                    lastYuvMatrix=yuvMatrix;
                    lastNominalRange=nominalRange;
                }
                D3D11_VIDEO_PROCESSOR_STREAM stream{};stream.Enable=TRUE;stream.pInputSurface=input.Get();
                DX(gpu->video_context->VideoProcessorBlt(processor.Get(),view.Get(),0,1,&stream));
            }else{
                swYuv.render(gpu->device,gpu->device_context,swap.Get(),f,dstRect);
            }
#ifdef STREAM_DXGI_LAB
            m2::lab.sample(hwnd,gpu,swap.Get(),width,height,f->pts);
#endif
        }
        if(metrics.enabled)metrics.blit.add(start);
        auto before=Clock::now();
        auto status=swap->Present(vsync?1:0,(!vsync&&tearing)?DXGI_PRESENT_ALLOW_TEARING:0);
        if(metrics.enabled){
            metrics.present.add(before);
            if(status==DXGI_STATUS_OCCLUDED)++metrics.occluded;
        }
        check(status,"DXGI Present");
    }
    ~Output(){
        if(gOutput==this){gOutput=nullptr;onFullscreenToggle=nullptr;}
        if(wait)CloseHandle(wait);if(hwnd)DestroyWindow(hwnd);
    }
};
static void resizeActiveOutput(){if(gOutput)gOutput->resizeToClient();}
extern "C" __declspec(dllexport) int stream_play(){
    _setmode(_fileno(stdin),_O_BINARY);
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    SetPriorityClass(GetCurrentProcess(),HIGH_PRIORITY_CLASS);
    struct TimerPeriod {
        bool ok;
        TimerPeriod(){ ok = timeBeginPeriod(1) == TIMERR_NOERROR; }
        ~TimerPeriod(){ if(ok) timeEndPeriod(1); }
    } timer_period;
    const bool vsync=getenv("STREAM_VSYNC")&&atoi(getenv("STREAM_VSYNC"))==1;
    int delay=getenv("STREAM_DELAY_MS")?std::clamp(atoi(getenv("STREAM_DELAY_MS")),0,200):0;
    Input input;Mailbox box;Output output;
    std::thread worker(decode,std::ref(input),std::ref(box));
    const bool waitForSlot=!getenv("STREAM_DXGI_WAIT")||atoi(getenv("STREAM_DXGI_WAIT"))!=0;
    bool ownsSlot=false;
    unsigned shown=0;
    std::vector<double> durations;
    try{
        for(;;){
            MSG msg{};
            while(PeekMessageW(&msg,nullptr,0,0,PM_REMOVE)){
                if(msg.message==WM_QUIT){controls.shutdownHook();ExitProcess(0);}
                TranslateMessage(&msg);DispatchMessageW(&msg);
            }
            controls.drainHookKeys();
            controls.send(output.hwnd);
            if(output.wait&&waitForSlot&&!ownsSlot){
                auto start=Clock::now();
                DWORD rc=MsgWaitForMultipleObjects(1,&output.wait,FALSE,50,QS_ALLINPUT);
                if(metrics.enabled)metrics.wait.add(start);
                if(rc==WAIT_OBJECT_0+1)continue;
                if(rc==WAIT_TIMEOUT)++metrics.timeouts;
                if(rc==WAIT_FAILED)throw std::runtime_error("DXGI wait");
                if(rc==WAIT_TIMEOUT&&!box.done)continue;
                ownsSlot=true;
            }
            Clock::time_point t;bool last=box.done;
            AVFrame* f=box.tryTake(t);
            if(!f){
                if(last)break;
                if(box.frameEvent){
                    MsgWaitForMultipleObjects(1,&box.frameEvent,FALSE,15,QS_ALLINPUT);
                    continue;
                }
                f=box.take(t);
                if(!f){if(box.done)break;continue;}
            }
            if(metrics.enabled)metrics.queue.add(t);
            if(!output.hwnd)output.init(input.device,f,input.codecId.load(std::memory_order_relaxed));
#ifdef STREAM_DXGI_LAB
            if(!shown)m2::lab.start(input.raw);
#endif
            output.show(f,vsync);
            if(input.trace)fprintf(stderr,"PRES %lld %.7f\n",(long long)f->pts,std::chrono::duration<double>(Clock::now().time_since_epoch()).count());
            ownsSlot=false;av_frame_free(&f);++shown;
            auto duration=std::chrono::duration<double,std::milli>(Clock::now()-t).count();
            if(durations.size()<60000)durations.push_back(duration);else durations[shown%60000]=duration;
            if(metrics.enabled)metrics.total.add(t);
            if(metrics.enabled||metrics.visible)metrics.tick(shown,box.drops.load(),duration);
            if(delay)Sleep(delay);
        }
    }catch(const std::exception& e){fprintf(stderr,"present: %s\n",e.what());fflush(stderr);ExitProcess(2);}
    worker.join();
    metrics.report();
    std::sort(durations.begin(),durations.end());
    auto pct=[&](double quantile){return durations.empty()?0.0:durations[size_t((durations.size()-1)*quantile)];};
    fprintf(stderr,"startup_drops=%u steady_drops=%u\n",box.firstSecondDrops,box.drops-box.firstSecondDrops);
    fprintf(stderr,"decoded=%u presented=%u superseded=%u ready_to_present_ms p50=%.3f p95=%.3f p99=%.3f\n",box.decoded,shown,box.drops.load(),pct(.5),pct(.95),pct(.99));
    return box.failed||!shown||box.decoded!=shown+box.drops?1:0;
}




