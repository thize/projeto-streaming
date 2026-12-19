#pragma once
#include <d3d11.h>
#include <stdexcept>
#include <cstdio>
#include <atomic>
#include <thread>
#include <wrl/client.h>
#include "engine_pipe.h"
#include "sdk/nvEncodeAPI.h"

// One fixed-size SDR BGRA target. Public methods run on the render thread.
class EngineEncoder {
    NV_ENCODE_API_FUNCTION_LIST api{};
    HMODULE dll=nullptr;
    void* session=nullptr;
    NV_ENC_REGISTERED_PTR registered=nullptr;
    NV_ENC_OUTPUT_PTR output=nullptr;
    HANDLE pipe=INVALID_HANDLE_VALUE;
    UINT width=0,height=0;
    uint64_t index=0;
    Microsoft::WRL::ComPtr<ID3D11Texture2D> source,stage;
    Microsoft::WRL::ComPtr<ID3D11DeviceContext> context;
    HANDLE completed=nullptr;
    NV_ENC_INPUT_PTR mapped=nullptr;
    bool eventRegistered=false;
    std::thread worker;
    std::atomic<bool> busy=false,failed=false,stopping=false;
    unsigned skipped=0;
    bool deliver(const NV_ENC_LOCK_BITSTREAM& lock){
        DWORD n=lock.bitstreamSizeInBytes,written=0;
        return WriteFile(pipe,&n,4,&written,nullptr)&&written==4&&
            WriteFile(pipe,lock.bitstreamBufferPtr,n,&written,nullptr)&&written==n;
    }
    void drain(){
        for(;;){
            DWORD result=WaitForSingleObject(completed,INFINITE);
            if(stopping && !busy)return;
            if(result!=WAIT_OBJECT_0){failed=true;busy=false;return;}
            NV_ENC_LOCK_BITSTREAM lock{};lock.version=NV_ENC_LOCK_BITSTREAM_VER;lock.outputBitstream=output;
            bool ok=api.nvEncLockBitstream(session,&lock)==NV_ENC_SUCCESS;
            if(ok){
                ok=deliver(lock);
                if(api.nvEncUnlockBitstream(session,output)!=NV_ENC_SUCCESS)ok=false;
            }
            if(!ok)failed=true;
            busy=false;
            if(stopping)return;
        }
    }
    void releaseInput(){
        if(mapped){api.nvEncUnmapInputResource(session,mapped);mapped=nullptr;}
    }
    void check(NVENCSTATUS s,const char* where){
        if(s!=NV_ENC_SUCCESS){
            fprintf(stderr,"%s NVENC status=%d\n",where,(int)s);
            throw std::runtime_error(where);
        }
    }
public:
    EngineEncoder()=default;
    EngineEncoder(const EngineEncoder&)=delete;
    EngineEncoder& operator=(const EngineEncoder&)=delete;
    void open(ID3D11Device* device,ID3D11Texture2D* texture,unsigned fps,unsigned kbps){
        if(session||!device||!texture||fps<15||fps>144||kbps<500||kbps>100000)throw std::runtime_error("config");
        D3D11_TEXTURE2D_DESC d{};texture->GetDesc(&d);
        if(d.Format!=DXGI_FORMAT_B8G8R8A8_UNORM||d.SampleDesc.Count!=1||d.ArraySize!=1||d.MipLevels!=1)
            throw std::runtime_error("expected BGRA8");
        width=d.Width;height=d.Height;device->GetImmediateContext(&context);
        dll=LoadLibraryExW(L"nvEncodeAPI64.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(!dll)throw std::runtime_error("NVIDIA driver");
        using Create=NVENCSTATUS(NVENCAPI*)(NV_ENCODE_API_FUNCTION_LIST*);
        auto create=(Create)GetProcAddress(dll,"NvEncodeAPICreateInstance");
        if(!create)throw std::runtime_error("NVENC driver API");
        api.version=NV_ENCODE_API_FUNCTION_LIST_VER;
        check(create(&api),"functions");
        NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS p{};
        p.version=NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER;p.apiVersion=NVENCAPI_VERSION;
        p.deviceType=NV_ENC_DEVICE_TYPE_DIRECTX;p.device=device;
        check(api.nvEncOpenEncodeSessionEx(&p,&session),"open");
        NV_ENC_PRESET_CONFIG preset{};
        preset.version=NV_ENC_PRESET_CONFIG_VER;preset.presetCfg.version=NV_ENC_CONFIG_VER;
        check(api.nvEncGetEncodePresetConfigEx(session,NV_ENC_CODEC_H264_GUID,NV_ENC_PRESET_P2_GUID,
            NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY,&preset),"preset");
        auto& cfg=preset.presetCfg;
        cfg.frameIntervalP=1;cfg.gopLength=fps;
        cfg.encodeCodecConfig.h264Config.repeatSPSPPS=1;cfg.encodeCodecConfig.h264Config.enableFillerDataInsertion=1;
        cfg.encodeCodecConfig.h264Config.idrPeriod=fps;
        auto& rc=cfg.rcParams;
        rc.rateControlMode=NV_ENC_PARAMS_RC_CBR;rc.averageBitRate=rc.maxBitRate=kbps*1000;
        rc.vbvBufferSize=kbps*2000/fps;rc.vbvInitialDelay=rc.vbvBufferSize;
        rc.zeroReorderDelay=1;rc.enableLookahead=0;rc.lookaheadDepth=0;
        NV_ENC_INITIALIZE_PARAMS init{};
        init.version=NV_ENC_INITIALIZE_PARAMS_VER;init.encodeGUID=NV_ENC_CODEC_H264_GUID;
        init.presetGUID=NV_ENC_PRESET_P2_GUID;init.tuningInfo=NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY;
        init.encodeWidth=init.darWidth=width;init.encodeHeight=init.darHeight=height;
        init.frameRateNum=fps;init.frameRateDen=1;init.enablePTD=1;init.encodeConfig=&cfg;
        if(getenv("STREAM_ASYNC_NVENC")&&!strcmp(getenv("STREAM_ASYNC_NVENC"),"1")){
            init.enableEncodeAsync=1;
            source=texture;

            d.BindFlags=D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE;
            d.MiscFlags=0;d.Usage=D3D11_USAGE_DEFAULT;d.CPUAccessFlags=0;
            if(FAILED(device->CreateTexture2D(&d,nullptr,&stage)))throw std::runtime_error("async surface");
            texture=stage.Get();
        }
        check(api.nvEncInitializeEncoder(session,&init),"init");
        NV_ENC_REGISTER_RESOURCE r{};r.version=NV_ENC_REGISTER_RESOURCE_VER;
        r.resourceType=NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX;r.resourceToRegister=texture;
        r.width=width;r.height=height;r.bufferFormat=NV_ENC_BUFFER_FORMAT_ARGB;
        check(api.nvEncRegisterResource(session,&r),"register");registered=r.registeredResource;
        NV_ENC_CREATE_BITSTREAM_BUFFER b{};b.version=NV_ENC_CREATE_BITSTREAM_BUFFER_VER;
        check(api.nvEncCreateBitstreamBuffer(session,&b),"bitstream");output=b.bitstreamBuffer;
        if(init.enableEncodeAsync){
            completed=CreateEventW(nullptr,FALSE,FALSE,nullptr);
            if(!completed)throw std::runtime_error("NVENC event");
            NV_ENC_EVENT_PARAMS e{};e.version=NV_ENC_EVENT_PARAMS_VER;e.completionEvent=completed;
            check(api.nvEncRegisterAsyncEvent(session,&e),"register event");
            eventRegistered=true;
            worker=std::thread([this]{drain();});
            fprintf(stderr,"async_nvenc=1 capacity=1\n");
        }
        fprintf(stderr,"nvenc_api=%d.%d registered=%ux%u\n",NVENCAPI_MAJOR_VERSION,NVENCAPI_MINOR_VERSION,width,height);
    }
    bool connected() const{return pipe!=INVALID_HANDLE_VALUE;}
    bool connect(){
        auto name=channel();
        if(name.empty()||connected()||!output)return false;
        pipe=CreateFileA(name.c_str(),GENERIC_WRITE,0,nullptr,OPEN_EXISTING,SECURITY_SQOS_PRESENT|SECURITY_IDENTIFICATION,nullptr);
        if(connected()&&completed){
            DWORD mode=PIPE_NOWAIT;
            if(!SetNamedPipeHandleState(pipe,&mode,nullptr,nullptr))throw std::runtime_error("pipe mode");
        }
        if(connected())index=0;
        return connected();
    }
    // Submit immediately after rendering, before Present. No CPU pixel transfer.
    bool submit(){
        if(!connected())return false;
        if(completed){
            if(busy){fprintf(stderr,"encoder_busy=%u\n",++skipped);return false;}
            releaseInput();
            if(failed.exchange(false)){CloseHandle(pipe);pipe=INVALID_HANDLE_VALUE;return false;}
            context->CopyResource(stage.Get(),source.Get());

        }
        context->Flush();
        NV_ENC_MAP_INPUT_RESOURCE map{};map.version=NV_ENC_MAP_INPUT_RESOURCE_VER;map.registeredResource=registered;
        check(api.nvEncMapInputResource(session,&map),"map");
        NV_ENC_PIC_PARAMS pic{};pic.version=NV_ENC_PIC_PARAMS_VER;
        pic.inputWidth=width;pic.inputHeight=height;pic.inputBuffer=map.mappedResource;
        pic.outputBitstream=output;pic.bufferFmt=map.mappedBufferFmt;
        pic.pictureStruct=NV_ENC_PIC_STRUCT_FRAME;pic.inputTimeStamp=index++;
        if(index==1)pic.encodePicFlags=NV_ENC_PIC_FLAG_FORCEIDR|NV_ENC_PIC_FLAG_OUTPUT_SPSPPS;
        if(completed){
            pic.completionEvent=completed;
            mapped=map.mappedResource;
            busy=true;
            auto status=api.nvEncEncodePicture(session,&pic);
            if(status!=NV_ENC_SUCCESS){busy=false;releaseInput();check(status,"async submit");}
            return true;
        }
        auto status=api.nvEncEncodePicture(session,&pic);
        NV_ENC_LOCK_BITSTREAM lock{};lock.version=NV_ENC_LOCK_BITSTREAM_VER;lock.outputBitstream=output;
        if(status==NV_ENC_SUCCESS)status=api.nvEncLockBitstream(session,&lock);
        if(status!=NV_ENC_SUCCESS){api.nvEncUnmapInputResource(session,map.mappedResource);check(status,"submit");}
        bool ok=deliver(lock);
        api.nvEncUnlockBitstream(session,output);
        api.nvEncUnmapInputResource(session,map.mappedResource);
        if(!ok){CloseHandle(pipe);pipe=INVALID_HANDLE_VALUE;}
        return ok;
    }
    ~EngineEncoder(){
        if(worker.joinable()){
            stopping=true;
            if(!busy)SetEvent(completed);
            worker.join();
        }
        releaseInput();
        if(eventRegistered){
            NV_ENC_EVENT_PARAMS e{};e.version=NV_ENC_EVENT_PARAMS_VER;e.completionEvent=completed;
            api.nvEncUnregisterAsyncEvent(session,&e);
        }
        if(completed)CloseHandle(completed);
        if(connected())CloseHandle(pipe);
        if(output)api.nvEncDestroyBitstreamBuffer(session,output);
        if(registered)api.nvEncUnregisterResource(session,registered);
        if(session)api.nvEncDestroyEncoder(session);
        if(dll)FreeLibrary(dll);
    }
};


