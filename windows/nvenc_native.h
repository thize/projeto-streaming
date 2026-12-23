#pragma once
// Native D3D11 NVENC v12.2 wrapper with zero-copy AYUV (YUV 4:4:4), HLSL/VP NV12/P010 (4:2:0),
// async event completion, split-frame encoding, CBR low-delay RC, dynamic bitrate reconfigure,
// Reference Frame Invalidation (RFI), and Periodic Intra-Refresh.
#include <windows.h>
#include <d3d11.h>
#include <d3dcompiler.h>
#include <wrl/client.h>
#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>
#include "sdk/nvEncodeAPI.h"

namespace hlsl_cache {
inline uint64_t fnv1a64(const void* data,size_t len,uint64_t h=14695981039346656037ull){
    const auto* p=static_cast<const uint8_t*>(data);
    for(size_t i=0;i<len;++i){h^=uint64_t(p[i]);h*=1099511628211ull;}
    return h;
}
inline uint64_t shaderKey(const char* src,size_t srcLen,const char* entry,const char* target){
    uint64_t h=fnv1a64(target,strlen(target));
    const uint8_t sep=0;
    h=fnv1a64(&sep,1,h);
    h=fnv1a64(entry,strlen(entry),h);
    h=fnv1a64(&sep,1,h);
    return fnv1a64(src,srcLen,h);
}
inline std::string diskPath(uint64_t key,bool createDirs){
    char base[MAX_PATH]{};
    DWORD n=GetEnvironmentVariableA("LOCALAPPDATA",base,MAX_PATH);
    if(n==0||n>=MAX_PATH-64)return {};
    std::string dir(base,n);
    dir+="\\Stream";
    if(createDirs)CreateDirectoryA(dir.c_str(),nullptr);
    dir+="\\shader_cache";
    if(createDirs)CreateDirectoryA(dir.c_str(),nullptr);
    char name[48]{};
    snprintf(name,sizeof(name),"\\v1_%016llx.dxbc",(unsigned long long)key);
    return dir+name;
}
inline bool readFileBytes(const std::string& path,std::vector<uint8_t>& out){
    if(path.empty())return false;
    HANDLE h=CreateFileA(path.c_str(),GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,FILE_ATTRIBUTE_NORMAL,nullptr);
    if(h==INVALID_HANDLE_VALUE)return false;
    LARGE_INTEGER sz{};
    bool ok=false;
    if(GetFileSizeEx(h,&sz)&&sz.QuadPart>=32&&sz.QuadPart<=512*1024){
        out.resize(size_t(sz.QuadPart));
        DWORD got=0;
        if(ReadFile(h,out.data(),DWORD(out.size()),&got,nullptr)&&got==DWORD(out.size())&&
           out[0]=='D'&&out[1]=='X'&&out[2]=='B'&&out[3]=='C'){
            ok=true;
        }
    }
    CloseHandle(h);
    if(!ok)out.clear();
    return ok;
}
inline void writeFileBytes(const std::string& path,const void* data,size_t len){
    if(path.empty()||!data||len<32||len>512*1024)return;
    char suffix[32]{};
    snprintf(suffix,sizeof(suffix),".tmp.%lu",(unsigned long)GetCurrentProcessId());
    std::string tmp=path+suffix;
    HANDLE h=CreateFileA(tmp.c_str(),GENERIC_WRITE,0,nullptr,CREATE_ALWAYS,FILE_ATTRIBUTE_NORMAL,nullptr);
    if(h==INVALID_HANDLE_VALUE)return;
    DWORD written=0;
    bool ok=WriteFile(h,data,DWORD(len),&written,nullptr)&&written==DWORD(len);
    CloseHandle(h);
    if(ok){
        if(!MoveFileExA(tmp.c_str(),path.c_str(),MOVEFILE_REPLACE_EXISTING)){
            DeleteFileA(tmp.c_str());
        }
    }else{
        DeleteFileA(tmp.c_str());
    }
}
inline std::mutex& cacheMutex(){
    static std::mutex m;
    return m;
}
inline std::unordered_map<uint64_t,std::vector<uint8_t>>& memCache(){
    static std::unordered_map<uint64_t,std::vector<uint8_t>> c;
    return c;
}
inline bool getBytecode(const char* hlsl,const char* entry,const char* target,std::vector<uint8_t>& out,bool skipCache,const char* errTag=nullptr){
    const size_t srcLen=strlen(hlsl);
    const uint64_t key=shaderKey(hlsl,srcLen,entry,target);
    if(!skipCache){
        {
            std::lock_guard<std::mutex> lk(cacheMutex());
            auto it=memCache().find(key);
            if(it!=memCache().end()){
                out=it->second;
                return true;
            }
        }
        std::vector<uint8_t> disk;
        if(readFileBytes(diskPath(key,false),disk)){
            {
                std::lock_guard<std::mutex> lk(cacheMutex());
                memCache()[key]=disk;
            }
            out=std::move(disk);
            return true;
        }
    }else{
        {
            std::lock_guard<std::mutex> lk(cacheMutex());
            memCache().erase(key);
        }
        std::string p=diskPath(key,false);
        if(!p.empty())DeleteFileA(p.c_str());
    }
    Microsoft::WRL::ComPtr<ID3DBlob> blob,err;
    if(FAILED(D3DCompile(hlsl,srcLen,nullptr,nullptr,nullptr,entry,target,0,0,&blob,&err))){
        if(errTag)fprintf(stderr,"%s=%s\n",errTag,err?(const char*)err->GetBufferPointer():"unknown");
        return false;
    }
    const auto* ptr=static_cast<const uint8_t*>(blob->GetBufferPointer());
    const size_t len=blob->GetBufferSize();
    out.assign(ptr,ptr+len);
    {
        std::lock_guard<std::mutex> lk(cacheMutex());
        memCache()[key]=out;
    }
    writeFileBytes(diskPath(key,true),ptr,len);
    return true;
}
inline bool createVertexShader(ID3D11Device* dev,const char* hlsl,const char* entry,ID3D11VertexShader** outVs,const char* errTag=nullptr){
    std::vector<uint8_t> bc;
    if(!getBytecode(hlsl,entry,"vs_5_0",bc,false,errTag))return false;
    if(SUCCEEDED(dev->CreateVertexShader(bc.data(),bc.size(),nullptr,outVs)))return true;
    if(!getBytecode(hlsl,entry,"vs_5_0",bc,true,errTag))return false;
    return SUCCEEDED(dev->CreateVertexShader(bc.data(),bc.size(),nullptr,outVs));
}
inline bool createPixelShader(ID3D11Device* dev,const char* hlsl,const char* entry,ID3D11PixelShader** outPs,const char* errTag=nullptr){
    std::vector<uint8_t> bc;
    if(!getBytecode(hlsl,entry,"ps_5_0",bc,false,errTag))return false;
    if(SUCCEEDED(dev->CreatePixelShader(bc.data(),bc.size(),nullptr,outPs)))return true;
    if(!getBytecode(hlsl,entry,"ps_5_0",bc,true,errTag))return false;
    return SUCCEEDED(dev->CreatePixelShader(bc.data(),bc.size(),nullptr,outPs));
}
} // namespace hlsl_cache

struct HlslNv12Converter {
    Microsoft::WRL::ComPtr<ID3D11VertexShader> vs;
    Microsoft::WRL::ComPtr<ID3D11PixelShader> psY;
    Microsoft::WRL::ComPtr<ID3D11PixelShader> psUv;
    Microsoft::WRL::ComPtr<ID3D11SamplerState> sampler;
    Microsoft::WRL::ComPtr<ID3D11Texture2D> yuvTex;
    Microsoft::WRL::ComPtr<ID3D11RenderTargetView> yRtv;
    Microsoft::WRL::ComPtr<ID3D11RenderTargetView> uvRtv;
    struct SrvCache {
        ID3D11Texture2D* tex=nullptr;
        Microsoft::WRL::ComPtr<ID3D11ShaderResourceView> srv;
    };
    SrvCache srvCache[4];
    int srvNext=0;
    UINT outW=0,outH=0;
    bool tenBit=false;
    bool ready=false;

    bool init(ID3D11Device* dev,UINT width,UINT height,bool wantTenBit){
        if(!ready||tenBit!=wantTenBit){
            vs.Reset();psY.Reset();psUv.Reset();sampler.Reset();
            const char* hlsl=wantTenBit?
                "Texture2D<float4> srcTex : register(t0);"
                "SamplerState linSampler : register(s0);"
                "struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };"
                "VSOut VSMain(uint id : SV_VertexID) {"
                "  VSOut o; o.uv = float2((id << 1) & 2, id & 2);"
                "  o.pos = float4(o.uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0); return o;"
                "}"
                "float PSY(VSOut i) : SV_Target {"
                "  float3 rgb = saturate(srcTex.Sample(linSampler, i.uv).rgb);"
                "  float y = (16.0 + (0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b) * 219.0) * (256.0 / 65535.0);"
                "  return saturate(y);"
                "}"
                "float2 PSUV(VSOut i) : SV_Target {"
                "  float3 rgb = saturate(srcTex.Sample(linSampler, i.uv).rgb);"
                "  float u = (128.0 + (-0.114572 * rgb.r - 0.385428 * rgb.g + 0.500000 * rgb.b) * 224.0) * (256.0 / 65535.0);"
                "  float v = (128.0 + (0.500000 * rgb.r - 0.454153 * rgb.g - 0.045847 * rgb.b) * 224.0) * (256.0 / 65535.0);"
                "  return float2(saturate(u), saturate(v));"
                "}"
                :
                "Texture2D<float4> srcTex : register(t0);"
                "SamplerState linSampler : register(s0);"
                "struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };"
                "VSOut VSMain(uint id : SV_VertexID) {"
                "  VSOut o; o.uv = float2((id << 1) & 2, id & 2);"
                "  o.pos = float4(o.uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0); return o;"
                "}"
                "float PSY(VSOut i) : SV_Target {"
                "  float3 rgb = saturate(srcTex.Sample(linSampler, i.uv).rgb);"
                "  return saturate((16.0 + (0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b) * 219.0) / 255.0);"
                "}"
                "float2 PSUV(VSOut i) : SV_Target {"
                "  float3 rgb = saturate(srcTex.Sample(linSampler, i.uv).rgb);"
                "  float u = (128.0 + (-0.114572 * rgb.r - 0.385428 * rgb.g + 0.500000 * rgb.b) * 224.0) / 255.0;"
                "  float v = (128.0 + (0.500000 * rgb.r - 0.454153 * rgb.g - 0.045847 * rgb.b) * 224.0) / 255.0;"
                "  return float2(saturate(u), saturate(v));"
                "}";
            if(!hlsl_cache::createVertexShader(dev,hlsl,"VSMain",vs.ReleaseAndGetAddressOf()))return false;
            if(!hlsl_cache::createPixelShader(dev,hlsl,"PSY",psY.ReleaseAndGetAddressOf()))return false;
            if(!hlsl_cache::createPixelShader(dev,hlsl,"PSUV",psUv.ReleaseAndGetAddressOf()))return false;
            D3D11_SAMPLER_DESC sd{};
            sd.Filter=D3D11_FILTER_MIN_MAG_MIP_LINEAR;
            sd.AddressU=sd.AddressV=sd.AddressW=D3D11_TEXTURE_ADDRESS_CLAMP;
            sd.MaxLOD=D3D11_FLOAT32_MAX;
            if(FAILED(dev->CreateSamplerState(&sd,&sampler)))return false;
            tenBit=wantTenBit;
            ready=true;
        }
        if(outW!=width||outH!=height||!yuvTex||!yRtv||!uvRtv){
            yRtv.Reset();uvRtv.Reset();yuvTex.Reset();
            D3D11_TEXTURE2D_DESC td{};
            td.Width=width;td.Height=height;
            td.MipLevels=1;td.ArraySize=1;
            td.Format=wantTenBit?DXGI_FORMAT_P010:DXGI_FORMAT_NV12;
            td.SampleDesc.Count=1;
            td.Usage=D3D11_USAGE_DEFAULT;
            td.BindFlags=D3D11_BIND_RENDER_TARGET;
            if(FAILED(dev->CreateTexture2D(&td,nullptr,&yuvTex)))return false;
            D3D11_RENDER_TARGET_VIEW_DESC yDesc{};
            yDesc.Format=wantTenBit?DXGI_FORMAT_R16_UNORM:DXGI_FORMAT_R8_UNORM;
            yDesc.ViewDimension=D3D11_RTV_DIMENSION_TEXTURE2D;
            if(FAILED(dev->CreateRenderTargetView(yuvTex.Get(),&yDesc,&yRtv)))return false;
            D3D11_RENDER_TARGET_VIEW_DESC uvDesc{};
            uvDesc.Format=wantTenBit?DXGI_FORMAT_R16G16_UNORM:DXGI_FORMAT_R8G8_UNORM;
            uvDesc.ViewDimension=D3D11_RTV_DIMENSION_TEXTURE2D;
            if(FAILED(dev->CreateRenderTargetView(yuvTex.Get(),&uvDesc,&uvRtv)))return false;
            outW=width;outH=height;
        }
        return true;
    }

    ID3D11ShaderResourceView* cachedSrv(ID3D11Device* dev,ID3D11Texture2D* src){
        for(auto& e:srvCache){
            if(e.tex==src&&e.srv)return e.srv.Get();
        }
        Microsoft::WRL::ComPtr<ID3D11ShaderResourceView> srv;
        if(FAILED(dev->CreateShaderResourceView(src,nullptr,&srv)))return nullptr;
        auto& slot=srvCache[srvNext];
        slot.tex=src;slot.srv=srv;
        srvNext=(srvNext+1)&3;
        return srv.Get();
    }

    bool convert(ID3D11Device* dev,ID3D11DeviceContext* ctx,ID3D11Texture2D* srcBgra,bool cacheInputView=true){
        Microsoft::WRL::ComPtr<ID3D11ShaderResourceView> transientSrv;
        ID3D11ShaderResourceView* srv=nullptr;
        if(cacheInputView){
            srv=cachedSrv(dev,srcBgra);
        }else{
            if(FAILED(dev->CreateShaderResourceView(srcBgra,nullptr,&transientSrv)))return false;
            srv=transientSrv.Get();
        }
        if(!srv||!yRtv||!uvRtv)return false;
        ctx->OMSetBlendState(nullptr,nullptr,0xffffffff);
        ctx->IASetInputLayout(nullptr);
        ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        ctx->VSSetShader(vs.Get(),nullptr,0);
        ctx->PSSetShaderResources(0,1,&srv);
        ctx->PSSetSamplers(0,1,sampler.GetAddressOf());

        D3D11_VIEWPORT vpY{0,0,float(outW),float(outH),0,1};
        ctx->RSSetViewports(1,&vpY);
        ID3D11RenderTargetView* rtvY=yRtv.Get();
        ctx->OMSetRenderTargets(1,&rtvY,nullptr);
        ctx->PSSetShader(psY.Get(),nullptr,0);
        ctx->Draw(3,0);

        D3D11_VIEWPORT vpUv{0,0,float(outW/2),float(outH/2),0,1};
        ctx->RSSetViewports(1,&vpUv);
        ID3D11RenderTargetView* rtvUv=uvRtv.Get();
        ctx->OMSetRenderTargets(1,&rtvUv,nullptr);
        ctx->PSSetShader(psUv.Get(),nullptr,0);
        ctx->Draw(3,0);

        ID3D11ShaderResourceView* nullSrv=nullptr;
        ctx->PSSetShaderResources(0,1,&nullSrv);
        ID3D11RenderTargetView* nullRtv=nullptr;
        ctx->OMSetRenderTargets(1,&nullRtv,nullptr);
        return true;
    }

    void reset(){
        for(auto& e:srvCache){e.srv.Reset();e.tex=nullptr;}
        srvNext=0;
        uvRtv.Reset();yRtv.Reset();yuvTex.Reset();
        sampler.Reset();psUv.Reset();psY.Reset();vs.Reset();
        outW=outH=0;ready=false;
    }
};

struct AyuvConverter {
    Microsoft::WRL::ComPtr<ID3D11VertexShader> vs;
    Microsoft::WRL::ComPtr<ID3D11PixelShader> ps;
    Microsoft::WRL::ComPtr<ID3D11SamplerState> sampler;
    Microsoft::WRL::ComPtr<ID3D11Texture2D> ayuvTex;
    Microsoft::WRL::ComPtr<ID3D11RenderTargetView> ayuvRtv;
    struct SrvCache {
        ID3D11Texture2D* tex=nullptr;
        Microsoft::WRL::ComPtr<ID3D11ShaderResourceView> srv;
    };
    SrvCache srvCache[2];
    int srvNext=0;
    UINT outW=0,outH=0;
    bool ready=false;

    bool init(ID3D11Device* dev,UINT width,UINT height){
        if(!ready){
            static const char* hlsl =
                "Texture2D<float4> srcTex : register(t0);"
                "SamplerState linSampler : register(s0);"
                "struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };"
                "VSOut VSMain(uint id : SV_VertexID) {"
                "  VSOut o;"
                "  o.uv = float2((id << 1) & 2, id & 2);"
                "  o.pos = float4(o.uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);"
                "  return o;"
                "}"
                "uint4 PSMain(VSOut i) : SV_Target {"
                "  float3 rgb = saturate(srcTex.Sample(linSampler, i.uv).rgb);"
                "  float y = round(clamp(16.0 + (0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b) * 219.0, 16.0, 235.0));"
                "  float u = round(clamp(128.0 + (-0.114572 * rgb.r - 0.385428 * rgb.g + 0.500000 * rgb.b) * 224.0, 16.0, 240.0));"
                "  float v = round(clamp(128.0 + (0.500000 * rgb.r - 0.454153 * rgb.g - 0.045847 * rgb.b) * 224.0, 16.0, 240.0));"
                "  return uint4(uint(v), uint(u), uint(y), 0u);"
                "}";
            if(!hlsl_cache::createVertexShader(dev,hlsl,"VSMain",vs.ReleaseAndGetAddressOf(),"ayuv_vs_fail"))return false;
            if(!hlsl_cache::createPixelShader(dev,hlsl,"PSMain",ps.ReleaseAndGetAddressOf(),"ayuv_ps_fail"))return false;
            D3D11_SAMPLER_DESC sd{};
            sd.Filter=D3D11_FILTER_MIN_MAG_MIP_LINEAR;
            sd.AddressU=sd.AddressV=sd.AddressW=D3D11_TEXTURE_ADDRESS_CLAMP;
            sd.MaxLOD=D3D11_FLOAT32_MAX;
            if(FAILED(dev->CreateSamplerState(&sd,&sampler)))return false;
            ready=true;
        }
        if(outW!=width||outH!=height||!ayuvTex||!ayuvRtv){
            ayuvTex.Reset();ayuvRtv.Reset();
            D3D11_TEXTURE2D_DESC td{};
            td.Width=width;td.Height=height;
            td.MipLevels=1;td.ArraySize=1;
            td.Format=DXGI_FORMAT_AYUV;
            td.SampleDesc.Count=1;
            td.Usage=D3D11_USAGE_DEFAULT;
            td.BindFlags=D3D11_BIND_RENDER_TARGET;
            HRESULT hr=dev->CreateTexture2D(&td,nullptr,&ayuvTex);
            if(FAILED(hr)){
                fprintf(stderr,"ayuv_tex_hr=%08lx\n",hr);
                return false;
            }
            D3D11_RENDER_TARGET_VIEW_DESC rtvd{};
            rtvd.Format=DXGI_FORMAT_R8G8B8A8_UINT;
            rtvd.ViewDimension=D3D11_RTV_DIMENSION_TEXTURE2D;
            hr=dev->CreateRenderTargetView(ayuvTex.Get(),&rtvd,&ayuvRtv);
            if(FAILED(hr)){
                fprintf(stderr,"ayuv_rtv_hr=%08lx\n",hr);
                return false;
            }
            outW=width;outH=height;
        }
        return true;
    }

    ID3D11ShaderResourceView* cachedSrv(ID3D11Device* dev,ID3D11Texture2D* src){
        for(auto& e:srvCache){
            if(e.tex==src&&e.srv)return e.srv.Get();
        }
        Microsoft::WRL::ComPtr<ID3D11ShaderResourceView> srv;
        if(FAILED(dev->CreateShaderResourceView(src,nullptr,&srv)))return nullptr;
        auto& slot=srvCache[srvNext];
        slot.tex=src;
        slot.srv=srv;
        srvNext=(srvNext+1)&1;
        return srv.Get();
    }

    bool convert(ID3D11Device* dev,ID3D11DeviceContext* ctx,ID3D11Texture2D* srcBgra,bool cacheInputView=true){
        Microsoft::WRL::ComPtr<ID3D11ShaderResourceView> transientSrv;
        ID3D11ShaderResourceView* srv=nullptr;
        if(cacheInputView){
            srv=cachedSrv(dev,srcBgra);
        }else{
            if(FAILED(dev->CreateShaderResourceView(srcBgra,nullptr,&transientSrv)))return false;
            srv=transientSrv.Get();
        }
        if(!srv||!ayuvRtv)return false;
        D3D11_VIEWPORT vp{0,0,float(outW),float(outH),0,1};
        ctx->RSSetViewports(1,&vp);
        ID3D11RenderTargetView* rtv=ayuvRtv.Get();
        ctx->OMSetRenderTargets(1,&rtv,nullptr);
        ctx->OMSetBlendState(nullptr,nullptr,0xffffffff);
        ctx->IASetInputLayout(nullptr);
        ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        ctx->VSSetShader(vs.Get(),nullptr,0);
        ctx->PSSetShader(ps.Get(),nullptr,0);
        ctx->PSSetShaderResources(0,1,&srv);
        ctx->PSSetSamplers(0,1,sampler.GetAddressOf());
        ctx->Draw(3,0);
        ID3D11ShaderResourceView* nullSrv=nullptr;
        ctx->PSSetShaderResources(0,1,&nullSrv);
        ID3D11RenderTargetView* nullRtv=nullptr;
        ctx->OMSetRenderTargets(1,&nullRtv,nullptr);
        return true;
    }

    void reset(){
        for(auto& e:srvCache){e.srv.Reset();e.tex=nullptr;}
        srvNext=0;
        ayuvRtv.Reset();ayuvTex.Reset();
        sampler.Reset();ps.Reset();vs.Reset();
        outW=outH=0;ready=false;
    }
};

struct DirectYuv420Converter {
    Microsoft::WRL::ComPtr<ID3D11VideoProcessorEnumerator> enumerator;
    Microsoft::WRL::ComPtr<ID3D11VideoProcessor> processor;
    Microsoft::WRL::ComPtr<ID3D11Texture2D> yuvTex;
    Microsoft::WRL::ComPtr<ID3D11VideoProcessorOutputView> ov;
    struct InputCache {
        ID3D11Texture2D* tex=nullptr;
        Microsoft::WRL::ComPtr<ID3D11VideoProcessorInputView> iv;
    };
    InputCache inputCache[2];
    int cacheNext=0;
    int srcW=0,srcH=0,outW=0,outH=0;

    bool init(ID3D11Device* dev,ID3D11VideoDevice* vdev,ID3D11VideoContext* vctx,
              int sw,int sh,int dw,int dh,int fps,bool tenBit){
        reset();
        srcW=sw;srcH=sh;outW=dw;outH=dh;
        D3D11_TEXTURE2D_DESC td{};
        td.Width=UINT(outW);td.Height=UINT(outH);
        td.MipLevels=1;td.ArraySize=1;
        td.Format=tenBit?DXGI_FORMAT_P010:DXGI_FORMAT_NV12;
        td.SampleDesc.Count=1;
        td.Usage=D3D11_USAGE_DEFAULT;
        td.BindFlags=D3D11_BIND_RENDER_TARGET;
        if(FAILED(dev->CreateTexture2D(&td,nullptr,&yuvTex)))return false;
        D3D11_VIDEO_PROCESSOR_CONTENT_DESC desc{};
        desc.InputWidth=UINT(sw);desc.InputHeight=UINT(sh);
        desc.OutputWidth=UINT(dw);desc.OutputHeight=UINT(dh);
        desc.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
        desc.InputFrameRate=desc.OutputFrameRate={UINT(fps),1};
        desc.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
        if(FAILED(vdev->CreateVideoProcessorEnumerator(&desc,&enumerator)))return false;
        if(FAILED(vdev->CreateVideoProcessor(enumerator.Get(),0,&processor)))return false;
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC ovd{};
        ovd.ViewDimension=D3D11_VPOV_DIMENSION_TEXTURE2D;
        if(FAILED(vdev->CreateVideoProcessorOutputView(yuvTex.Get(),enumerator.Get(),&ovd,&ov)))return false;
        D3D11_VIDEO_PROCESSOR_COLOR_SPACE rgb{},yuv{};
        rgb.Nominal_Range=2;yuv.YCbCr_Matrix=1;yuv.Nominal_Range=1;
        RECT sRect{0,0,LONG(sw),LONG(sh)};
        RECT dRect{0,0,LONG(dw),LONG(dh)};
        vctx->VideoProcessorSetStreamAutoProcessingMode(processor.Get(),0,FALSE);
        vctx->VideoProcessorSetStreamSourceRect(processor.Get(),0,TRUE,&sRect);
        vctx->VideoProcessorSetOutputTargetRect(processor.Get(),TRUE,&dRect);
        vctx->VideoProcessorSetStreamColorSpace(processor.Get(),0,&rgb);
        vctx->VideoProcessorSetOutputColorSpace(processor.Get(),&yuv);
        return true;
    }

    ID3D11VideoProcessorInputView* cachedIv(ID3D11VideoDevice* vdev,ID3D11Texture2D* src){
        for(auto& e:inputCache){
            if(e.tex==src&&e.iv)return e.iv.Get();
        }
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC ivd{};
        ivd.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
        Microsoft::WRL::ComPtr<ID3D11VideoProcessorInputView> iv;
        if(FAILED(vdev->CreateVideoProcessorInputView(src,enumerator.Get(),&ivd,&iv)))return nullptr;
        auto& slot=inputCache[cacheNext];
        slot.tex=src;slot.iv=iv;
        cacheNext=(cacheNext+1)&1;
        return iv.Get();
    }

    bool convert(ID3D11VideoDevice* vdev,ID3D11VideoContext* vctx,ID3D11Texture2D* src,bool cacheInputView=true){
        Microsoft::WRL::ComPtr<ID3D11VideoProcessorInputView> transientIv;
        ID3D11VideoProcessorInputView* iv=nullptr;
        if(cacheInputView){
            iv=cachedIv(vdev,src);
        }else{
            D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC ivd{};
            ivd.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
            if(FAILED(vdev->CreateVideoProcessorInputView(src,enumerator.Get(),&ivd,&transientIv)))return false;
            iv=transientIv.Get();
        }
        if(!iv||!ov)return false;
        D3D11_VIDEO_PROCESSOR_STREAM stream{};
        stream.Enable=TRUE;stream.pInputSurface=iv;
        return SUCCEEDED(vctx->VideoProcessorBlt(processor.Get(),ov.Get(),0,1,&stream));
    }

    void reset(){
        for(auto& e:inputCache){e.iv.Reset();e.tex=nullptr;}
        cacheNext=0;
        ov.Reset();yuvTex.Reset();processor.Reset();enumerator.Reset();
        srcW=srcH=outW=outH=0;
    }
};

struct NativeNvenc {
    HMODULE dll=nullptr;
    NV_ENCODE_API_FUNCTION_LIST api{};
    void* session=nullptr;
    NV_ENC_REGISTERED_PTR registered=nullptr;
    NV_ENC_OUTPUT_PTR bitstream=nullptr;
    NV_ENC_CONFIG encCfg{};
    NV_ENC_INITIALIZE_PARAMS initParams{};
    NV_ENC_BUFFER_FORMAT bufferFmt=NV_ENC_BUFFER_FORMAT_NV12;
    GUID encodeGuid{};
    AyuvConverter ayuv;
    HlslNv12Converter hlslNv12;
    DirectYuv420Converter yuv420;
    Microsoft::WRL::ComPtr<ID3D11Texture2D> argbTex;
    HANDLE asyncEvent=nullptr;
    bool useAsync=true;
    bool useHlslNv12=true;
    bool useDirectArgb=false;
    bool useCbr=true;
    int splitMode=1;
    int twoPassMode=0;
    int refCount=5;
    int slicesPerFrame=1;
    int codecId=0;
    int outW=0,outH=0,fps=60;
    bool yuv444=false;
    bool tenBit=false;
    bool gameMode=false;
    bool rfiSupported=false;
    bool intraRefreshActive=false,endlessGop=false;
    bool openOk=false;
    bool hasValidInput=false;
    double lastConvMs=0.0;
    double lastEncMs=0.0;

    static int envInt(const char* k,int def){
        if(auto v=getenv(k))return atoi(v);
        return def;
    }

    uint32_t vbvFor(int kbps) const{
        if(useCbr){
            const int pct=gameMode?100:125;
            return uint32_t(std::max<int64_t>(int64_t(kbps)*1000*pct/(int64_t(fps)*100),65536));
        }
        return uint32_t(std::max<int64_t>(int64_t(kbps)*(gameMode?1200:1500)/fps,65536));
    }

    int queryCap(GUID guid,NV_ENC_CAPS cap){
        int val=0;
        NV_ENC_CAPS_PARAM param{};
        param.version=NV_ENC_CAPS_PARAM_VER;
        param.capsToQuery=cap;
        if(api.nvEncGetEncodeCaps(session,guid,&param,&val)!=NV_ENC_SUCCESS)return 0;
        return val;
    }

    bool open(ID3D11Device* dev,ID3D11DeviceContext* ctx,ID3D11VideoDevice* vdev,ID3D11VideoContext* vctx,
              int cid,int srcW,int srcH,int dstW,int dstH,int targetFps,int kbps,
              bool wantYuv444,bool wantTenBit,bool wantGameMode){
        close();
        codecId=cid;outW=dstW;outH=dstH;fps=targetFps;gameMode=wantGameMode;
        dll=LoadLibraryExW(L"nvEncodeAPI64.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(!dll){fprintf(stderr,"native_nvenc_fail=load_dll\n");return false;}
        using CreateFn=NVENCSTATUS(NVENCAPI*)(NV_ENCODE_API_FUNCTION_LIST*);
        auto createFn=reinterpret_cast<CreateFn>(GetProcAddress(dll,"NvEncodeAPICreateInstance"));
        if(!createFn){fprintf(stderr,"native_nvenc_fail=get_proc\n");close();return false;}
        memset(&api,0,sizeof(api));
        api.version=NV_ENCODE_API_FUNCTION_LIST_VER;
        NVENCSTATUS st=createFn(&api);
        if(st!=NV_ENC_SUCCESS){fprintf(stderr,"native_nvenc_fail=create_instance_%d\n",int(st));close();return false;}

        NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS openParams{};
        openParams.version=NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER;
        openParams.deviceType=NV_ENC_DEVICE_TYPE_DIRECTX;
        openParams.device=dev;
        openParams.apiVersion=NVENCAPI_VERSION;
        st=api.nvEncOpenEncodeSessionEx(&openParams,&session);
        if(st!=NV_ENC_SUCCESS||!session){fprintf(stderr,"native_nvenc_fail=open_session_%d\n",int(st));close();return false;}

        encodeGuid=(cid==1)?NV_ENC_CODEC_H264_GUID:(cid==2?NV_ENC_CODEC_HEVC_GUID:NV_ENC_CODEC_AV1_GUID);
        const bool cap444=(cid!=3)&&queryCap(encodeGuid,NV_ENC_CAPS_SUPPORT_YUV444_ENCODE)!=0;
        const bool cap10=(cid!=1)&&queryCap(encodeGuid,NV_ENC_CAPS_SUPPORT_10BIT_ENCODE)!=0;
        rfiSupported=queryCap(encodeGuid,NV_ENC_CAPS_SUPPORT_REF_PIC_INVALIDATION)!=0;
        const bool capIr=queryCap(encodeGuid,NV_ENC_CAPS_SUPPORT_INTRA_REFRESH)!=0;
        const bool capSingleIr=queryCap(encodeGuid,NV_ENC_CAPS_SINGLE_SLICE_INTRA_REFRESH)!=0;

        yuv444=(wantYuv444&&cid!=3&&cap444);
        tenBit=(!yuv444&&wantTenBit&&cid!=1&&cap10);
        if(wantYuv444&&!yuv444){
            fprintf(stderr,"native_nvenc_warn=yuv444_unavailable codec=%d cap444=%d\n",cid,int(cap444));
        }
        intraRefreshActive=gameMode&&capIr;
        bufferFmt=yuv444?NV_ENC_BUFFER_FORMAT_AYUV
            :(tenBit?NV_ENC_BUFFER_FORMAT_YUV420_10BIT:NV_ENC_BUFFER_FORMAT_NV12);

        NV_ENC_PRESET_CONFIG presetCfg{};
        presetCfg.version=NV_ENC_PRESET_CONFIG_VER;
        presetCfg.presetCfg.version=NV_ENC_CONFIG_VER;
        st=api.nvEncGetEncodePresetConfigEx(session,encodeGuid,NV_ENC_PRESET_P1_GUID,
            NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY,&presetCfg);
        if(st!=NV_ENC_SUCCESS){fprintf(stderr,"native_nvenc_fail=preset_%d\n",int(st));close();return false;}

        encCfg=presetCfg.presetCfg;
        encCfg.version=NV_ENC_CONFIG_VER;
        encCfg.frameIntervalP=1;
        // The host sets it for a client that asks for a keyframe whenever it needs one.
        endlessGop=!gameMode&&envInt("STREAM_ENDLESS_GOP",0)!=0;
        encCfg.gopLength=intraRefreshActive||endlessGop?NVENC_INFINITE_GOPLENGTH:uint32_t(fps*5);

        // AV1 CBR with ULTRA_LOW_LATENCY pads static 6 fps desktop frames up to kbps/fps (~167 KB/frame).
        // Use constrained VBR (maxBitRate == averageBitRate + tight VBV) by default on AV1 unless overridden.
        useCbr=(cid==3)?(envInt("STREAM_NVENC_AV1_CBR",0)!=0):(envInt("STREAM_NVENC_CBR",1)!=0);
        useAsync=envInt("STREAM_NVENC_ASYNC",1)!=0;
        useHlslNv12=envInt("STREAM_HLSL_NV12",1)!=0;
        useDirectArgb=(envInt("STREAM_NVENC_DIRECT_ARGB",0)!=0)&&!tenBit&&srcW==dstW&&srcH==dstH&&cid!=3;
        splitMode=envInt("STREAM_NVENC_SPLIT",1);
        if(cid==1||(splitMode!=0&&splitMode!=1&&splitMode!=2&&splitMode!=3&&splitMode!=15))splitMode=0;
        twoPassMode=envInt("STREAM_NVENC_TWOPASS",0);
        refCount=std::max(1,std::min(16,envInt("STREAM_NVENC_REFS",cid==3?8:5)));
        slicesPerFrame=std::max(1,std::min(8,envInt("STREAM_NVENC_SLICES",1)));
        if(useDirectArgb)bufferFmt=NV_ENC_BUFFER_FORMAT_ARGB;

        auto& rc=encCfg.rcParams;
        rc.rateControlMode=useCbr?NV_ENC_PARAMS_RC_CBR:NV_ENC_PARAMS_RC_VBR;
        rc.averageBitRate=uint32_t(kbps)*1000;
        rc.maxBitRate=uint32_t(kbps)*1000;
        rc.vbvBufferSize=vbvFor(kbps);
        rc.vbvInitialDelay=rc.vbvBufferSize;
        if(useCbr)rc.lowDelayKeyFrameScale=1;
        rc.enableLookahead=0;
        rc.enableAQ=0;
        rc.enableTemporalAQ=0;
        rc.zeroReorderDelay=1;
        rc.multiPass=(twoPassMode==1)?NV_ENC_TWO_PASS_QUARTER_RESOLUTION
            :((twoPassMode==2)?NV_ENC_TWO_PASS_FULL_RESOLUTION:NV_ENC_MULTI_PASS_DISABLED);

        if(cid==1){
            encCfg.profileGUID=yuv444?NV_ENC_H264_PROFILE_HIGH_444_GUID:NV_ENC_H264_PROFILE_HIGH_GUID;
            auto& h=encCfg.encodeCodecConfig.h264Config;
            h.level=NV_ENC_LEVEL_AUTOSELECT;
            h.chromaFormatIDC=yuv444?3u:1u;
            h.separateColourPlaneFlag=0;
            h.repeatSPSPPS=1;
            h.enableFillerDataInsertion=0;
            h.idrPeriod=encCfg.gopLength;
            h.maxNumRefFrames=rfiSupported?uint32_t(refCount):0u;
            if(rfiSupported)h.numRefL0=NV_ENC_NUM_REF_FRAMES_AUTOSELECT;
            if(slicesPerFrame>1){h.sliceMode=3;h.sliceModeData=uint32_t(slicesPerFrame);}
            else{h.sliceMode=0;h.sliceModeData=0;}
            if(intraRefreshActive){
                h.enableIntraRefresh=1;
                h.intraRefreshPeriod=uint32_t(fps*5);
                h.intraRefreshCnt=uint32_t(fps);
                h.singleSliceIntraRefresh=capSingleIr?1u:0u;
            }
            auto& vui=h.h264VUIParameters;
            vui.videoSignalTypePresentFlag=1;
            vui.videoFormat=NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED;
            vui.videoFullRangeFlag=0;
            vui.colourDescriptionPresentFlag=1;
            vui.colourPrimaries=NV_ENC_VUI_COLOR_PRIMARIES_BT709;
            vui.transferCharacteristics=NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709;
            vui.colourMatrix=NV_ENC_VUI_MATRIX_COEFFS_BT709;
        }else if(cid==2){
            encCfg.profileGUID=yuv444?NV_ENC_HEVC_PROFILE_FREXT_GUID
                :(tenBit?NV_ENC_HEVC_PROFILE_MAIN10_GUID:NV_ENC_HEVC_PROFILE_MAIN_GUID);
            auto& h=encCfg.encodeCodecConfig.hevcConfig;
            h.level=NV_ENC_LEVEL_AUTOSELECT;
            h.chromaFormatIDC=yuv444?3u:1u;
            h.inputBitDepth=tenBit?NV_ENC_BIT_DEPTH_10:NV_ENC_BIT_DEPTH_8;
            h.outputBitDepth=tenBit?NV_ENC_BIT_DEPTH_10:NV_ENC_BIT_DEPTH_8;
            h.repeatSPSPPS=1;
            h.enableFillerDataInsertion=0;
            h.idrPeriod=encCfg.gopLength;
            h.maxNumRefFramesInDPB=rfiSupported?uint32_t(refCount):0u;
            if(slicesPerFrame>1){h.sliceMode=3;h.sliceModeData=uint32_t(slicesPerFrame);}
            else{h.sliceMode=0;h.sliceModeData=0;}
            if(intraRefreshActive){
                h.enableIntraRefresh=1;
                h.intraRefreshPeriod=uint32_t(fps*5);
                h.intraRefreshCnt=uint32_t(fps);
                h.singleSliceIntraRefresh=capSingleIr?1u:0u;
            }
            auto& vui=h.hevcVUIParameters;
            vui.videoSignalTypePresentFlag=1;
            vui.videoFormat=NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED;
            vui.videoFullRangeFlag=0;
            vui.colourDescriptionPresentFlag=1;
            vui.colourPrimaries=NV_ENC_VUI_COLOR_PRIMARIES_BT709;
            vui.transferCharacteristics=NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709;
            vui.colourMatrix=NV_ENC_VUI_MATRIX_COEFFS_BT709;
        }else{
            encCfg.profileGUID=NV_ENC_AV1_PROFILE_MAIN_GUID;
            auto& a=encCfg.encodeCodecConfig.av1Config;
            a.level=NV_ENC_LEVEL_AV1_AUTOSELECT;
            a.tier=NV_ENC_TIER_AV1_0;
            a.chromaFormatIDC=1u;
            a.inputBitDepth=tenBit?NV_ENC_BIT_DEPTH_10:NV_ENC_BIT_DEPTH_8;
            a.outputBitDepth=tenBit?NV_ENC_BIT_DEPTH_10:NV_ENC_BIT_DEPTH_8;
            a.repeatSeqHdr=1;
            a.enableBitstreamPadding=0;
            a.idrPeriod=encCfg.gopLength;
            a.maxNumRefFramesInDPB=rfiSupported?uint32_t(refCount):0u;
            a.outputAnnexBFormat=0;
            if(intraRefreshActive){
                a.enableIntraRefresh=1;
                a.intraRefreshPeriod=uint32_t(fps*5);
                a.intraRefreshCnt=uint32_t(fps);
            }
            a.colorPrimaries=NV_ENC_VUI_COLOR_PRIMARIES_BT709;
            a.transferCharacteristics=NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709;
            a.matrixCoefficients=NV_ENC_VUI_MATRIX_COEFFS_BT709;
            a.colorRange=0;
        }

        memset(&initParams,0,sizeof(initParams));
        initParams.version=NV_ENC_INITIALIZE_PARAMS_VER;
        initParams.encodeGUID=encodeGuid;
        initParams.presetGUID=NV_ENC_PRESET_P1_GUID;
        initParams.tuningInfo=NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY;
        initParams.encodeWidth=UINT(outW);
        initParams.encodeHeight=UINT(outH);
        initParams.darWidth=UINT(outW);
        initParams.darHeight=UINT(outH);
        initParams.frameRateNum=UINT(fps);
        initParams.frameRateDen=1;
        initParams.enablePTD=1;
        initParams.enableEncodeAsync=useAsync?1u:0u;
        if(cid!=1)initParams.splitEncodeMode=uint32_t(splitMode);
        initParams.maxEncodeWidth=UINT(outW);
        initParams.maxEncodeHeight=UINT(outH);
        initParams.encodeConfig=&encCfg;
        st=api.nvEncInitializeEncoder(session,&initParams);
        if(st!=NV_ENC_SUCCESS&&useAsync){
            fprintf(stderr,"native_nvenc_warn=async_fallback_%d\n",int(st));
            useAsync=false;
            initParams.enableEncodeAsync=0;
            st=api.nvEncInitializeEncoder(session,&initParams);
        }
        if(st!=NV_ENC_SUCCESS&&cid!=1&&splitMode!=0){
            fprintf(stderr,"native_nvenc_warn=split_fallback_%d\n",int(st));
            splitMode=0;
            initParams.splitEncodeMode=0;
            st=api.nvEncInitializeEncoder(session,&initParams);
        }
        if(st!=NV_ENC_SUCCESS){fprintf(stderr,"native_nvenc_fail=init_%d\n",int(st));close();return false;}

        if(useAsync){
            asyncEvent=CreateEventW(nullptr,FALSE,FALSE,nullptr);
            if(asyncEvent){
                NV_ENC_EVENT_PARAMS evp{};
                evp.version=NV_ENC_EVENT_PARAMS_VER;
                evp.completionEvent=asyncEvent;
                if(api.nvEncRegisterAsyncEvent(session,&evp)!=NV_ENC_SUCCESS){
                    CloseHandle(asyncEvent);asyncEvent=nullptr;useAsync=false;
                    fprintf(stderr,"native_nvenc_warn=register_event_fail\n");
                }
            }else{
                useAsync=false;
            }
        }

        ID3D11Texture2D* texToReg=nullptr;
        if(useDirectArgb){
            D3D11_TEXTURE2D_DESC td{};
            td.Width=UINT(outW);td.Height=UINT(outH);
            td.MipLevels=1;td.ArraySize=1;
            td.Format=DXGI_FORMAT_B8G8R8A8_UNORM;
            td.SampleDesc.Count=1;
            td.Usage=D3D11_USAGE_DEFAULT;
            td.BindFlags=D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE;
            if(FAILED(dev->CreateTexture2D(&td,nullptr,&argbTex))){
                fprintf(stderr,"native_nvenc_warn=argb_tex_fallback\n");
                useDirectArgb=false;
                bufferFmt=yuv444?NV_ENC_BUFFER_FORMAT_AYUV:(tenBit?NV_ENC_BUFFER_FORMAT_YUV420_10BIT:NV_ENC_BUFFER_FORMAT_NV12);
            }else{
                texToReg=argbTex.Get();
            }
        }
        if(!useDirectArgb){
            if(yuv444){
                if(!ayuv.init(dev,UINT(outW),UINT(outH))){fprintf(stderr,"native_nvenc_fail=ayuv_init\n");close();return false;}
                texToReg=ayuv.ayuvTex.Get();
            }else if(useHlslNv12&&hlslNv12.init(dev,UINT(outW),UINT(outH),tenBit)){
                texToReg=hlslNv12.yuvTex.Get();
            }else{
                if(useHlslNv12){fprintf(stderr,"native_nvenc_warn=hlsl_nv12_fallback\n");useHlslNv12=false;}
                if(!yuv420.init(dev,vdev,vctx,srcW,srcH,outW,outH,fps,tenBit)){
                    fprintf(stderr,"native_nvenc_fail=yuv420_init\n");close();return false;
                }
                texToReg=yuv420.yuvTex.Get();
            }
        }

        NV_ENC_REGISTER_RESOURCE reg{};
        reg.version=NV_ENC_REGISTER_RESOURCE_VER;
        reg.resourceType=NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX;
        reg.width=UINT(outW);
        reg.height=UINT(outH);
        reg.pitch=0;
        reg.subResourceIndex=0;
        reg.resourceToRegister=texToReg;
        reg.bufferFormat=bufferFmt;
        reg.bufferUsage=NV_ENC_INPUT_IMAGE;
        st=api.nvEncRegisterResource(session,&reg);
        if(st!=NV_ENC_SUCCESS){fprintf(stderr,"native_nvenc_fail=register_%d fmt=%u\n",int(st),unsigned(bufferFmt));close();return false;}
        registered=reg.registeredResource;

        NV_ENC_CREATE_BITSTREAM_BUFFER bs{};
        bs.version=NV_ENC_CREATE_BITSTREAM_BUFFER_VER;
        st=api.nvEncCreateBitstreamBuffer(session,&bs);
        if(st!=NV_ENC_SUCCESS){fprintf(stderr,"native_nvenc_fail=bitstream_%d\n",int(st));close();return false;}
        bitstream=bs.bitstreamBuffer;

        (void)ctx;
        openOk=true;
        return true;
    }

    bool invalidateRefFrames(uint64_t firstTs,uint64_t lastTs){
        if(!openOk||!session||!rfiSupported)return false;
        const uint64_t endTs=std::min(lastTs,firstTs+15);
        bool anyOk=false;
        for(uint64_t ts=firstTs;ts<=endTs;++ts){
            if(api.nvEncInvalidateRefFrames(session,ts)==NV_ENC_SUCCESS)anyOk=true;
        }
        return anyOk;
    }

    bool reconfigureBitrate(int newKbps){
        if(!openOk||!session)return false;
        auto& rc=encCfg.rcParams;
        rc.averageBitRate=uint32_t(newKbps)*1000;
        rc.maxBitRate=uint32_t(newKbps)*1000;
        rc.vbvBufferSize=vbvFor(newKbps);
        rc.vbvInitialDelay=rc.vbvBufferSize;
        initParams.encodeConfig=&encCfg;
        NV_ENC_RECONFIGURE_PARAMS rec{};
        rec.version=NV_ENC_RECONFIGURE_PARAMS_VER;
        rec.reInitEncodeParams=initParams;
        rec.resetEncoder=0;
        rec.forceIDR=0;
        NVENCSTATUS st=api.nvEncReconfigureEncoder(session,&rec);
        if(st!=NV_ENC_SUCCESS)fprintf(stderr,"native_nvenc_reconfig_fail=%d kbps=%d\n",int(st),newKbps);
        return st==NV_ENC_SUCCESS;
    }

    bool encode(ID3D11Device* dev,ID3D11DeviceContext* ctx,ID3D11VideoDevice* vdev,ID3D11VideoContext* vctx,
                ID3D11Texture2D* srcBgra,uint64_t frameId,bool forceIdr,
                std::vector<uint8_t>& outBytes,bool& outIsKey,bool cacheInputView=true,bool reuseLastInput=false){
        outBytes.clear();outIsKey=false;lastConvMs=0.0;lastEncMs=0.0;
        if(!openOk||!session||!registered||!bitstream)return false;
        auto t0=std::chrono::steady_clock::now();
        if(!(reuseLastInput&&hasValidInput)){
            if(useDirectArgb){
                ctx->CopyResource(argbTex.Get(),srcBgra);
            }else if(yuv444){
                if(!ayuv.convert(dev,ctx,srcBgra,cacheInputView))return false;
            }else if(useHlslNv12){
                if(!hlslNv12.convert(dev,ctx,srcBgra,cacheInputView))return false;
            }else{
                if(!yuv420.convert(vdev,vctx,srcBgra,cacheInputView))return false;
            }
            hasValidInput=true;
        }
        auto t1=std::chrono::steady_clock::now();
        lastConvMs=std::chrono::duration<double,std::milli>(t1-t0).count();

        if(ctx)ctx->Flush();

        NV_ENC_MAP_INPUT_RESOURCE map{};
        map.version=NV_ENC_MAP_INPUT_RESOURCE_VER;
        map.registeredResource=registered;
        NVENCSTATUS st=api.nvEncMapInputResource(session,&map);
        if(st!=NV_ENC_SUCCESS){fprintf(stderr,"native_nvenc_map_fail=%d\n",int(st));return false;}

        NV_ENC_PIC_PARAMS pic{};
        pic.version=NV_ENC_PIC_PARAMS_VER;
        pic.inputWidth=UINT(outW);
        pic.inputHeight=UINT(outH);
        pic.inputPitch=UINT(outW);
        pic.inputBuffer=map.mappedResource;
        pic.bufferFmt=map.mappedBufferFmt;
        pic.outputBitstream=bitstream;
        pic.pictureStruct=NV_ENC_PIC_STRUCT_FRAME;
        pic.pictureType=forceIdr?NV_ENC_PIC_TYPE_IDR:NV_ENC_PIC_TYPE_UNKNOWN;
        pic.encodePicFlags=forceIdr?(NV_ENC_PIC_FLAG_FORCEIDR|NV_ENC_PIC_FLAG_OUTPUT_SPSPPS):0u;
        pic.inputTimeStamp=frameId;
        pic.frameIdx=uint32_t(frameId);
        if(useAsync&&asyncEvent)pic.completionEvent=asyncEvent;

        st=api.nvEncEncodePicture(session,&pic);
        if(st!=NV_ENC_SUCCESS&&!(useAsync&&st==NV_ENC_ERR_NEED_MORE_INPUT)){
            fprintf(stderr,"native_nvenc_encode_fail=%d\n",int(st));
            api.nvEncUnmapInputResource(session,map.mappedResource);
            return false;
        }
        if(useAsync&&asyncEvent){
            if(WaitForSingleObject(asyncEvent,1000)!=WAIT_OBJECT_0){
                fprintf(stderr,"native_nvenc_async_wait_fail\n");
                api.nvEncUnmapInputResource(session,map.mappedResource);
                return false;
            }
        }

        NV_ENC_LOCK_BITSTREAM lock{};
        lock.version=NV_ENC_LOCK_BITSTREAM_VER;
        lock.outputBitstream=bitstream;
        st=api.nvEncLockBitstream(session,&lock);
        if(st!=NV_ENC_SUCCESS){
            fprintf(stderr,"native_nvenc_lock_fail=%d\n",int(st));
            api.nvEncUnmapInputResource(session,map.mappedResource);
            return false;
        }
        const uint8_t* ptr=static_cast<const uint8_t*>(lock.bitstreamBufferPtr);
        if(lock.bitstreamSizeInBytes>0&&lock.bitstreamSizeInBytes<=8388608&&ptr){
            outBytes.assign(ptr,ptr+lock.bitstreamSizeInBytes);
            outIsKey=(lock.pictureType==NV_ENC_PIC_TYPE_IDR||lock.pictureType==NV_ENC_PIC_TYPE_I);
        }
        api.nvEncUnlockBitstream(session,bitstream);
        api.nvEncUnmapInputResource(session,map.mappedResource);
        auto t2=std::chrono::steady_clock::now();
        lastEncMs=std::chrono::duration<double,std::milli>(t2-t1).count();
        return !outBytes.empty();
    }

    void close(){
        if(session){
            if(asyncEvent){
                NV_ENC_EVENT_PARAMS evp{};
                evp.version=NV_ENC_EVENT_PARAMS_VER;
                evp.completionEvent=asyncEvent;
                api.nvEncUnregisterAsyncEvent(session,&evp);
                CloseHandle(asyncEvent);
                asyncEvent=nullptr;
            }
            if(bitstream){api.nvEncDestroyBitstreamBuffer(session,bitstream);bitstream=nullptr;}
            if(registered){api.nvEncUnregisterResource(session,registered);registered=nullptr;}
            api.nvEncDestroyEncoder(session);
            session=nullptr;
        }else if(asyncEvent){
            CloseHandle(asyncEvent);
            asyncEvent=nullptr;
        }
        ayuv.reset();
        hlslNv12.reset();
        yuv420.reset();
        argbTex.Reset();
        if(dll){FreeLibrary(dll);dll=nullptr;}
        memset(&api,0,sizeof(api));
        openOk=false;hasValidInput=false;yuv444=false;tenBit=false;useDirectArgb=false;rfiSupported=false;intraRefreshActive=false;
    }

    ~NativeNvenc(){close();}
};
