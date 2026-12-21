#pragma once
// Native D3D11 NVENC v12.0 wrapper with zero-copy AYUV (YUV 4:4:4), NV12/P010 (4:2:0),
// dynamic bitrate reconfigure, Reference Frame Invalidation (RFI), and Periodic Intra-Refresh.
#include <windows.h>
#include <d3d11.h>
#include <d3dcompiler.h>
#include <wrl/client.h>
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <vector>
#include "sdk/nvEncodeAPI.h"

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
            Microsoft::WRL::ComPtr<ID3DBlob> vsBlob,psBlob,err;
            if(FAILED(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"VSMain","vs_5_0",0,0,&vsBlob,&err))){
                fprintf(stderr,"ayuv_vs_fail=%s\n",err?(const char*)err->GetBufferPointer():"unknown");
                return false;
            }
            if(FAILED(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"PSMain","ps_5_0",0,0,&psBlob,&err))){
                fprintf(stderr,"ayuv_ps_fail=%s\n",err?(const char*)err->GetBufferPointer():"unknown");
                return false;
            }
            if(FAILED(dev->CreateVertexShader(vsBlob->GetBufferPointer(),vsBlob->GetBufferSize(),nullptr,&vs)))return false;
            if(FAILED(dev->CreatePixelShader(psBlob->GetBufferPointer(),psBlob->GetBufferSize(),nullptr,&ps)))return false;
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

    bool convert(ID3D11Device* dev,ID3D11DeviceContext* ctx,ID3D11Texture2D* srcBgra){
        ID3D11ShaderResourceView* srv=cachedSrv(dev,srcBgra);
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

    bool convert(ID3D11VideoDevice* vdev,ID3D11VideoContext* vctx,ID3D11Texture2D* src){
        ID3D11VideoProcessorInputView* iv=cachedIv(vdev,src);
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
    DirectYuv420Converter yuv420;
    int codecId=0;
    int outW=0,outH=0,fps=60;
    bool yuv444=false;
    bool tenBit=false;
    bool gameMode=false;
    bool rfiSupported=false;
    bool intraRefreshActive=false;
    bool openOk=false;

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
        encCfg.gopLength=intraRefreshActive?NVENC_INFINITE_GOPLENGTH:uint32_t(fps*10);

        auto& rc=encCfg.rcParams;
        rc.rateControlMode=NV_ENC_PARAMS_RC_VBR;
        rc.averageBitRate=uint32_t(kbps)*1000;
        rc.maxBitRate=uint32_t(kbps)*1000;
        rc.vbvBufferSize=uint32_t(std::max<int64_t>(int64_t(kbps)*(gameMode?1200:1500)/fps,65536));
        rc.vbvInitialDelay=rc.vbvBufferSize;
        rc.enableLookahead=0;
        rc.enableAQ=0;
        rc.enableTemporalAQ=0;
        rc.zeroReorderDelay=1;
        rc.multiPass=NV_ENC_MULTI_PASS_DISABLED;

        if(cid==1){
            encCfg.profileGUID=yuv444?NV_ENC_H264_PROFILE_HIGH_444_GUID:NV_ENC_H264_PROFILE_HIGH_GUID;
            auto& h=encCfg.encodeCodecConfig.h264Config;
            h.level=NV_ENC_LEVEL_AUTOSELECT;
            h.chromaFormatIDC=yuv444?3u:1u;
            h.separateColourPlaneFlag=0;
            h.repeatSPSPPS=1;
            h.idrPeriod=encCfg.gopLength;
            h.maxNumRefFrames=rfiSupported?16u:0u;
            h.sliceMode=0;h.sliceModeData=0;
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
            h.pixelBitDepthMinus8=tenBit?2u:0u;
            h.repeatSPSPPS=1;
            h.idrPeriod=encCfg.gopLength;
            h.maxNumRefFramesInDPB=rfiSupported?16u:0u;
            h.sliceMode=0;h.sliceModeData=0;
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
            a.level=NV_ENC_LEVEL_AUTOSELECT;
            a.chromaFormatIDC=1u;
            a.inputPixelBitDepthMinus8=tenBit?2u:0u;
            a.pixelBitDepthMinus8=tenBit?2u:0u;
            a.repeatSeqHdr=1;
            a.idrPeriod=encCfg.gopLength;
            a.maxNumRefFramesInDPB=rfiSupported?16u:0u;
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
        initParams.enableEncodeAsync=0;
        initParams.maxEncodeWidth=UINT(outW);
        initParams.maxEncodeHeight=UINT(outH);
        initParams.encodeConfig=&encCfg;
        st=api.nvEncInitializeEncoder(session,&initParams);
        if(st!=NV_ENC_SUCCESS){fprintf(stderr,"native_nvenc_fail=init_%d\n",int(st));close();return false;}

        ID3D11Texture2D* texToReg=nullptr;
        if(yuv444){
            if(!ayuv.init(dev,UINT(outW),UINT(outH))){fprintf(stderr,"native_nvenc_fail=ayuv_init\n");close();return false;}
            texToReg=ayuv.ayuvTex.Get();
        }else{
            if(!yuv420.init(dev,vdev,vctx,srcW,srcH,outW,outH,fps,tenBit)){
                fprintf(stderr,"native_nvenc_fail=yuv420_init\n");close();return false;
            }
            texToReg=yuv420.yuvTex.Get();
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
        rc.vbvBufferSize=uint32_t(std::max<int64_t>(int64_t(newKbps)*(gameMode?1200:1500)/fps,65536));
        rc.vbvInitialDelay=rc.vbvBufferSize;
        initParams.encodeConfig=&encCfg;
        NV_ENC_RECONFIGURE_PARAMS rec{};
        rec.version=NV_ENC_RECONFIGURE_PARAMS_VER;
        rec.reInitEncodeParams=initParams;
        rec.resetEncoder=0;
        rec.forceIDR=0;
        return api.nvEncReconfigureEncoder(session,&rec)==NV_ENC_SUCCESS;
    }

    bool encode(ID3D11Device* dev,ID3D11DeviceContext* ctx,ID3D11VideoDevice* vdev,ID3D11VideoContext* vctx,
                ID3D11Texture2D* srcBgra,uint64_t frameId,bool forceIdr,
                std::vector<uint8_t>& outBytes,bool& outIsKey){
        outBytes.clear();outIsKey=false;
        if(!openOk||!session||!registered||!bitstream)return false;
        if(yuv444){
            if(!ayuv.convert(dev,ctx,srcBgra))return false;
        }else{
            if(!yuv420.convert(vdev,vctx,srcBgra))return false;
        }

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

        st=api.nvEncEncodePicture(session,&pic);
        if(st!=NV_ENC_SUCCESS){
            fprintf(stderr,"native_nvenc_encode_fail=%d\n",int(st));
            api.nvEncUnmapInputResource(session,map.mappedResource);
            return false;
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
        return !outBytes.empty();
    }

    void close(){
        if(session){
            if(bitstream){api.nvEncDestroyBitstreamBuffer(session,bitstream);bitstream=nullptr;}
            if(registered){api.nvEncUnregisterResource(session,registered);registered=nullptr;}
            api.nvEncDestroyEncoder(session);
            session=nullptr;
        }
        ayuv.reset();
        yuv420.reset();
        if(dll){FreeLibrary(dll);dll=nullptr;}
        memset(&api,0,sizeof(api));
        openOk=false;yuv444=false;tenBit=false;rfiSupported=false;intraRefreshActive=false;
    }

    ~NativeNvenc(){close();}
};
