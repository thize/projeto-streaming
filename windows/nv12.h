#pragma once
#include <wrl/client.h>
#include <d3d11.h>
extern "C" {
#include <libavutil/hwcontext_d3d11va.h>
}
// Keep captured pixels on the original adapter. The encoder owns a ref to the pool.
struct Nv12 {
    AVBufferRef *pool=nullptr;
    AVD3D11VADeviceContext *dev=nullptr;
    Microsoft::WRL::ComPtr<ID3D11VideoProcessorEnumerator> enumerator;
    Microsoft::WRL::ComPtr<ID3D11VideoProcessor> processor;
    struct InputCache {
        ID3D11Texture2D* tex=nullptr;
        UINT slice=0;
        Microsoft::WRL::ComPtr<ID3D11VideoProcessorInputView> view;
    };
    InputCache inputCache[2];
    int cacheNext=0;
    int w=0,h=0;
    int outW=0,outH=0;
    bool tenBit=false;
    static void expect(HRESULT r){
        if(FAILED(r)){fprintf(stderr,"NV12 HRESULT=%08lx\n",r);exit(3);}
    }
    void openDevice(AVBufferRef* devRef,int srcW,int srcH,int dstW,int dstH,int fps,bool ten=false){
        close();
        auto deviceCtx=(AVHWDeviceContext*)devRef->data;
        dev=(AVD3D11VADeviceContext*)deviceCtx->hwctx;
        if(!dev->video_device||!dev->video_context)exit(3);
        w=srcW;h=srcH;
        outW=dstW;outH=dstH;
        tenBit=ten;
        pool=av_hwframe_ctx_alloc(devRef);
        if(!pool)exit(2);
        auto ctx=(AVHWFramesContext*)pool->data;
        ctx->width=outW;ctx->height=outH;
        ctx->format=AV_PIX_FMT_D3D11;
        ctx->sw_format=tenBit?AV_PIX_FMT_P010LE:AV_PIX_FMT_NV12;
        auto hw=(AVD3D11VAFramesContext*)ctx->hwctx;
        hw->BindFlags=D3D11_BIND_RENDER_TARGET;
        check(av_hwframe_ctx_init(pool),"NV12 pool");
        D3D11_VIDEO_PROCESSOR_CONTENT_DESC desc{};
        desc.InputWidth=w;desc.InputHeight=h;
        desc.OutputWidth=outW;desc.OutputHeight=outH;
        desc.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
        desc.InputFrameRate=desc.OutputFrameRate={UINT(fps),1};
        desc.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
        expect(dev->video_device->CreateVideoProcessorEnumerator(&desc,&enumerator));
        expect(dev->video_device->CreateVideoProcessor(enumerator.Get(),0,&processor));
        dev->lock(dev->lock_ctx);
        D3D11_VIDEO_PROCESSOR_COLOR_SPACE rgb{},yuv{};
        rgb.Nominal_Range=2;yuv.YCbCr_Matrix=1;yuv.Nominal_Range=1;
        RECT srcRect{0,0,LONG(w),LONG(h)};
        RECT dstRect{0,0,LONG(outW),LONG(outH)};
        auto vc=dev->video_context;
        vc->VideoProcessorSetStreamAutoProcessingMode(processor.Get(),0,FALSE);
        vc->VideoProcessorSetStreamSourceRect(processor.Get(),0,TRUE,&srcRect);
        vc->VideoProcessorSetOutputTargetRect(processor.Get(),TRUE,&dstRect);
        vc->VideoProcessorSetStreamColorSpace(processor.Get(),0,&rgb);
        vc->VideoProcessorSetOutputColorSpace(processor.Get(),&yuv);
        dev->unlock(dev->lock_ctx);
    }
    void open(AVFrame* src,int width,int height,int fps,bool ten=false){
        auto input=(AVHWFramesContext*)src->hw_frames_ctx->data;
        openDevice(input->device_ref,src->width,src->height,width,height,fps,ten);
    }
    ID3D11VideoProcessorInputView* cachedInputView(ID3D11Texture2D* srcTex,UINT arraySlice){
        for(auto& e:inputCache){
            if(e.tex==srcTex&&e.slice==arraySlice&&e.view)return e.view.Get();
        }
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC input{};
        input.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
        input.Texture2D.ArraySlice=arraySlice;
        Microsoft::WRL::ComPtr<ID3D11VideoProcessorInputView> iv;
        expect(dev->video_device->CreateVideoProcessorInputView(srcTex,enumerator.Get(),&input,&iv));
        auto& slot=inputCache[cacheNext];
        slot.tex=srcTex;
        slot.slice=arraySlice;
        slot.view=iv;
        cacheNext=(cacheNext+1)&1;
        return iv.Get();
    }
    AVFrame* convertTexture(ID3D11Texture2D* srcTex,UINT arraySlice=0){
        AVFrame* dst=av_frame_alloc();
        if(!dst)exit(2);
        check(av_hwframe_get_buffer(pool,dst,0),"NV12 surface");
        ID3D11VideoProcessorInputView* iv=cachedInputView(srcTex,arraySlice);
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC output{};
        output.ViewDimension=D3D11_VPOV_DIMENSION_TEXTURE2D;
        Microsoft::WRL::ComPtr<ID3D11VideoProcessorOutputView> ov;
        expect(dev->video_device->CreateVideoProcessorOutputView((ID3D11Texture2D*)dst->data[0],enumerator.Get(),&output,&ov));
        dev->lock(dev->lock_ctx);
        D3D11_VIDEO_PROCESSOR_STREAM stream{};stream.Enable=TRUE;stream.pInputSurface=iv;
        auto hr=dev->video_context->VideoProcessorBlt(processor.Get(),ov.Get(),0,1,&stream);
        dev->unlock(dev->lock_ctx);
        expect(hr);
        dst->colorspace=AVCOL_SPC_BT709;
        dst->color_range=AVCOL_RANGE_MPEG;
        return dst;
    }
    void convert(AVFrame* src){
        AVFrame* dst=convertTexture((ID3D11Texture2D*)src->data[0],UINT(uintptr_t(src->data[1])));
        av_frame_unref(src);av_frame_move_ref(src,dst);av_frame_free(&dst);
    }
    void close(){
        for(auto& e:inputCache){e.view.Reset();e.tex=nullptr;e.slice=0;}
        cacheNext=0;
        processor.Reset();
        enumerator.Reset();
        av_buffer_unref(&pool);
        dev=nullptr;
    }
    ~Nv12(){close();}
};
