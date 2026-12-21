// Child process for the Windows host. No pixel readback or container.
#define NOMINMAX
#include "engine_pipe.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <chrono>
#include <algorithm>
#include <vector>
#include <dxgi1_2.h>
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
#include "capture_route.h"
#include "nv12.h"
#include "curtain.h"
#include <mmsystem.h>
#pragma comment(lib,"gdi32.lib")
#pragma comment(lib,"dxgi.lib")
#pragma comment(lib,"d3d11.lib")
#pragma comment(lib,"d3dcompiler.lib")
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
static bool correctDisplayDevice(ID3D11Device* d3dDevice,UINT index,const wchar_t* name,const wchar_t* identity){
    ComPtr<IDXGIDevice> device;
    ComPtr<IDXGIAdapter> adapter;
    ComPtr<IDXGIOutput> output;
    DXGI_OUTPUT_DESC desc{};
    DISPLAY_DEVICEW monitor{};monitor.cb=sizeof monitor;
    return SUCCEEDED(d3dDevice->QueryInterface(IID_PPV_ARGS(&device)))&&
        SUCCEEDED(device->GetAdapter(&adapter))&&SUCCEEDED(adapter->EnumOutputs(index,&output))&&
        SUCCEEDED(output->GetDesc(&desc))&&desc.AttachedToDesktop&&
        !_wcsicmp(desc.DeviceName,name)&&EnumDisplayDevicesW(name,0,&monitor,EDD_GET_DEVICE_INTERFACE_NAME)&&
        !_wcsicmp(monitor.DeviceID,identity);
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
                                        int width,int height,int fps,int rate,bool convert,bool tenBit){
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
    c->gop_size=fps*10;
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
    check(avcodec_open2(c,encoder,&opts),"encoder");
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

static bool pollStdinCommands(HANDLE control,bool commands,int& rate,int& digits,int& pendingRate,bool& force,bool& recover,bool canRecover){
    DWORD queued=0;
    bool change=false;
    if(commands&&PeekNamedPipe(control,nullptr,0,nullptr,&queued,nullptr)&&queued){
        char cmd[32];DWORD size=0;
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
                if(ch=='R'&&canRecover)recover=true;
                digits=-1;
            }
            change=requested!=rate;
            rate=requested;
        }
    }
    return change;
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
            ComPtr<ID3DBlob> vsBlob,psBlob,err;
            if(FAILED(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"VSMain","vs_5_0",0,0,&vsBlob,&err)))return false;
            if(FAILED(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"PSMain","ps_5_0",0,0,&psBlob,&err)))return false;
            if(FAILED(dev->CreateVertexShader(vsBlob->GetBufferPointer(),vsBlob->GetBufferSize(),nullptr,&vs)))return false;
            if(FAILED(dev->CreatePixelShader(psBlob->GetBufferPointer(),psBlob->GetBufferSize(),nullptr,&ps)))return false;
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
            td.BindFlags=D3D11_BIND_SHADER_RESOURCE;
            if(FAILED(dev->CreateTexture2D(&td,nullptr,&desktopTex)))return false;
            if(FAILED(dev->CreateShaderResourceView(desktopTex.Get(),nullptr,&desktopSrv)))return false;
            td.BindFlags=D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE;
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

static unsigned parseOutputIdx(const char* selector){
    if(!selector)return 0;
    const char* p=strstr(selector,"output_idx=");
    if(!p)return 0;
    int idx=atoi(p+11);
    return (idx>=0&&idx<32)?UINT(idx):0;
}

// Returns 0 on clean exit, 100 to request fallback to legacy ddagrab filter, or exits on fatal error.
static int runDirectDxgi(const char* selectorArg,const char* encName,const AVCodec* encoder,int fps,int& rate,int limit,bool tenBit,
                         const wchar_t* expected,const wchar_t* identity,HANDLE control,bool commands){
    AVBufferRef* hwDev=nullptr;
    if(av_hwdevice_ctx_create(&hwDev,AV_HWDEVICE_TYPE_D3D11VA,nullptr,nullptr,0)<0)return 100;
    auto devCtx=(AVHWDeviceContext*)hwDev->data;
    auto d3dCtx=(AVD3D11VADeviceContext*)devCtx->hwctx;
    if(!d3dCtx||!d3dCtx->device||!d3dCtx->device_context||!d3dCtx->video_device||!d3dCtx->video_context){
        av_buffer_unref(&hwDev);
        return 100;
    }
    ComPtr<ID3D10Multithread> mt;
    if(SUCCEEDED(d3dCtx->device->QueryInterface(IID_PPV_ARGS(&mt)))){
        mt->SetMultithreadProtected(TRUE);
    }
    setGpuRealtimePriority(d3dCtx->device);

    const bool dynamicOptionOff=getenv("STREAM_DYNAMIC_NVENC")&&atoi(getenv("STREAM_DYNAMIC_NVENC"))==0;
    bool dynamic=!dynamicOptionOff;
    bool trace=getenv("STREAM_TRACE")!=nullptr;
    CaptureRecovery recovery;
    int count=0,width=0,height=0,outW=0,outH=0,keys=0,epoch=0,lastKey=0;
    double start=0,sumMs=0,maxMs=0,lastPacket=0,lastRestart=-1;
    int digits=-1,pendingRate=0;
    bool recover=false;
    AVFrame* packetFrame=av_frame_alloc();
    AVPacket* packet=av_packet_alloc();
    if(!packetFrame||!packet)exit(2);

    do{
        recover=false;
        unsigned selected=parseOutputIdx(selectorArg);
        if(expected){
            CaptureRoute route;
            if(outputs(&route,expected,identity)!=0||!route.resolve()){
                if(!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");exit(9);}
                recovery.retry();Sleep(150);recover=true;continue;
            }
            selected=*route.resolve();
            fprintf(stderr,"capture_output_index=%u\n",selected);
        }
        ComPtr<IDXGIDevice> dxgiDev;
        ComPtr<IDXGIAdapter> adapter;
        ComPtr<IDXGIOutput> output;
        ComPtr<IDXGIOutput1> output1;
        ComPtr<IDXGIOutputDuplication> dupl;
        DXGI_OUTPUT_DESC outDesc{};
        if(FAILED(d3dCtx->device->QueryInterface(IID_PPV_ARGS(&dxgiDev)))||
           FAILED(dxgiDev->GetAdapter(&adapter))||
           FAILED(adapter->EnumOutputs(selected,&output))||
           FAILED(output->GetDesc(&outDesc))||
           outDesc.Rotation!=DXGI_MODE_ROTATION_IDENTITY||
           FAILED(output.As(&output1))){
            av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
            fprintf(stderr,"direct_dxgi=fallback reason=output_or_rotation\n");
            return 100;
        }
        HRESULT dupHr=output1->DuplicateOutput(d3dCtx->device,&dupl);
        if(dupHr==DXGI_ERROR_UNSUPPORTED||dupHr==E_ACCESSDENIED){
            av_packet_free(&packet);av_frame_free(&packetFrame);av_buffer_unref(&hwDev);
            fprintf(stderr,"direct_dxgi=fallback reason=dup_%08lx\n",dupHr);
            return 100;
        }
        if(FAILED(dupHr)){
            if(!recovery.available()){fprintf(stderr,"DuplicateOutput %08lx\n",dupHr);exit(5);}
            recovery.retry();Sleep(150);recover=true;continue;
        }
        if(expected&&!correctDisplayDevice(d3dCtx->device,selected,expected,identity)){
            if(!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");exit(9);}
            recovery.retry();Sleep(150);recover=true;continue;
        }
        DXGI_OUTDUPL_DESC duplDesc{};dupl->GetDesc(&duplDesc);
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
        converter.openDevice(hwDev,srcW,srcH,outW,outH,fps,tenBit);
        AVCodecContext* c=nullptr;
        bool hasDesktop=false;
        bool pendingDirty=false;
        bool formatChecked=false;
        double lastEncode=0;
        const double minInterval=0.92/double(fps);
        const double idleInterval=1.0/6.0;
        fprintf(stderr,"capture_mode=direct_dxgi source_size=%dx%d target_size=%dx%d\n",srcW,srcH,outW,outH);
        recovery.begin(now());

        while(!count||!limit||now()-start<limit){
            bool force=false;
            bool change=pollStdinCommands(control,commands,rate,digits,pendingRate,force,recover,recovery.available());
            if(recover)break;

            bool desktopChanged=false;
            bool cursorChanged=false;
            DXGI_OUTDUPL_FRAME_INFO fi{};
            ComPtr<IDXGIResource> res;
            HRESULT hr=dupl->AcquireNextFrame(force&&hasDesktop?0:4,&fi,&res);
            if(hr==S_OK){
                recovery.received(now());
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
                        d3dCtx->lock(d3dCtx->lock_ctx);
                        d3dCtx->device_context->CopyResource(compositor.desktopTex.Get(),frameTex.Get());
                        d3dCtx->unlock(d3dCtx->lock_ctx);
                        hasDesktop=true;
                        desktopChanged=true;
                    }
                }
                if(fi.LastMouseUpdateTime.QuadPart!=0){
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
                        }else{
                            compositor.shapeBytes.clear();
                        }
                    }
                }
                dupl->ReleaseFrame();
                if(desktopChanged||cursorChanged)pendingDirty=true;
            }else if(hr==DXGI_ERROR_WAIT_TIMEOUT){
                if(!hasDesktop&&recovery.stalled(now())){
                    if(!recovery.available())exit(5);
                    recover=true;break;
                }
            }else if(hr==DXGI_ERROR_ACCESS_LOST||hr==DXGI_ERROR_INVALID_CALL){
                if(!recovery.available()){fprintf(stderr,"AcquireNextFrame %08lx\n",hr);exit(5);}
                recover=true;break;
            }else{
                fprintf(stderr,"AcquireNextFrame unexpected %08lx\n",hr);
                if(!recovery.available())exit(5);
                recover=true;break;
            }

            if(!hasDesktop)continue;
            double tNow=now();
            bool shouldEncode=force||change||count==0||
                (pendingDirty&&(tNow-lastEncode>=minInterval))||
                (tNow-lastEncode>=idleInterval);
            if(!shouldEncode)continue;

            if(expected&&(count==0||recovery.recheck(fps))&&!correctDisplayDevice(d3dCtx->device,selected,expected,identity)){
                if(!recovery.available()){fprintf(stderr,"capture_output_changed=1\n");exit(9);}
                recover=true;break;
            }

            double capStart=tNow;
            d3dCtx->lock(d3dCtx->lock_ctx);
            ID3D11Texture2D* srcForNv12=compositor.composite(d3dCtx->device,d3dCtx->device_context);
            d3dCtx->unlock(d3dCtx->lock_ctx);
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
            }
            if(firstPacket){
                fprintf(stderr,"gpu_nv12=1 kbps=%d bframes=%d generation=%d next_frame=%d\n",rate,c->max_b_frames,epoch++,count+1);
            }
            if(!encoded){
                check(avcodec_send_frame(c,encFrame),"submit");
                check(avcodec_receive_packet(c,packet),"encode");
            }
            av_frame_free(&encFrame);
            pendingDirty=false;
            lastEncode=now();
            ++count;
            if(packet->size<=0||packet->size>8388608)exit(6);
            double ms=(lastEncode-capStart)*1000;
            if(firstPacket){
                if(!(packet->flags&AV_PKT_FLAG_KEY))exit(6);
                fprintf(stderr,"capture_ready=%d frame=%d gap_ms=%.3f input=%dx%d output=%dx%d\n",
                    epoch-1,count,lastPacket?(lastEncode-lastPacket)*1000:0,srcW,srcH,outW,outH);
            }
            lastPacket=lastEncode;
            sumMs+=ms;maxMs=std::max(maxMs,ms);
            if(packet->flags&AV_PKT_FLAG_KEY){++keys;lastKey=count;}
            if(force)fprintf(stderr,"recovery_frame=%d key=%d\n",count,int(bool(packet->flags&AV_PKT_FLAG_KEY)));
            if(trace)fprintf(stderr,"CAP %d %.7f %.7f converted=%.7f bytes=%d\n",count,capStart,lastEncode,converted,packet->size);
            if(count==1){
                unsigned char id=!strcmp(encName,"h264_nvenc")?1:!strcmp(encName,"hevc_nvenc")?2:3;
                if(fwrite(&id,1,1,stdout)!=1)exit(7);
                start=now();
            }
            if(fwrite(&packet->size,4,1,stdout)!=1||fwrite(packet->data,packet->size,1,stdout)!=1||fflush(stdout))exit(7);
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
    if(count)fprintf(stderr,"encoded=%d keyframes=%d encode_mean_ms=%.4f encode_max_ms=%.4f\n",count,keys,sumMs/count,maxMs);
    return 0;
}

int main(int argc,char** argv){
    if(argc==2&&!strcmp(argv[1],"--outputs"))return outputs();
    if(argc==3&&!strcmp(argv[1],"--cover"))return cover(argv[2]);
    SetPriorityClass(GetCurrentProcess(),HIGH_PRIORITY_CLASS);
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
    if(desktop&&(expected||identity)&&(!expected||!*expected||!identity||!*identity))return 9;
    const bool tenBit=(id!=1)&&getenv("STREAM_TEN")&&!strcmp(getenv("STREAM_TEN"),"1");
    auto control=GetStdHandle(STD_INPUT_HANDLE);
    const bool commands=control&&GetFileType(control)==FILE_TYPE_PIPE;
    auto encoder=avcodec_find_encoder_by_name(argv[3]);
    if(!encoder)return 2;

    const bool forceDdagrab=getenv("STREAM_CAPTURE_DDAGRAB")&&!strcmp(getenv("STREAM_CAPTURE_DDAGRAB"),"1");
    if(desktop&&!forceDdagrab){
        int rc=runDirectDxgi(argv[2],argv[3],encoder,fps,rate,limit,tenBit,expected,identity,control,commands);
        if(rc!=100)return rc;
    }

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
    if(!frame||!packet)return 2;
    AVCodecContext* c=nullptr;
    Nv12 converter;
    bool fresh=true;
    recovery.begin(now());
    while(!count||!limit||now()-start<limit){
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
        bool change=pollStdinCommands(control,commands,rate,digits,pendingRate,force,recover,recovery.available());
        if(recover)break;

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
            c=openNvencEncoder(encoder,argv[3],frame->hw_frames_ctx,frame->width,frame->height,fps,rate,convert,tenBit);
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
                convert?converter.w:width,convert?converter.h:height,outW,outH);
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
        fprintf(stderr,"capture_restart=%d\n",recovery.retry());
        double t=now();
        if(t-lastRestart<1.0)Sleep(150);
        lastRestart=t;
    }
    }while(recover);
    if(count)fprintf(stderr,"encoded=%d keyframes=%d encode_mean_ms=%.4f encode_max_ms=%.4f\n",count,keys,sumMs/count,maxMs);
    return 0;
}
