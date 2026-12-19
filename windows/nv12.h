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
    int w=0,h=0;
    static void expect(HRESULT r){
        if(FAILED(r)){fprintf(stderr,"NV12 HRESULT=%08lx\n",r);exit(3);}
    }
    void open(AVFrame* src,int width,int height,int fps){
        auto input=(AVHWFramesContext*)src->hw_frames_ctx->data;
        dev=(AVD3D11VADeviceContext*)input->device_ctx->hwctx;
        if(!dev->video_device||!dev->video_context)exit(3);
        w=src->width;h=src->height;
        pool=av_hwframe_ctx_alloc(input->device_ref);
        if(!pool)exit(2);
        auto ctx=(AVHWFramesContext*)pool->data;
        ctx->width=width;ctx->height=height;
        ctx->format=AV_PIX_FMT_D3D11;ctx->sw_format=AV_PIX_FMT_NV12;
        auto hw=(AVD3D11VAFramesContext*)ctx->hwctx;
        hw->BindFlags=D3D11_BIND_RENDER_TARGET;
        check(av_hwframe_ctx_init(pool),"NV12 pool");
        D3D11_VIDEO_PROCESSOR_CONTENT_DESC desc{};
        desc.InputWidth=w;desc.InputHeight=h;
        desc.OutputWidth=width;desc.OutputHeight=height;
        desc.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
        desc.InputFrameRate=desc.OutputFrameRate={UINT(fps),1};
        desc.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
        expect(dev->video_device->CreateVideoProcessorEnumerator(&desc,&enumerator));
        expect(dev->video_device->CreateVideoProcessor(enumerator.Get(),0,&processor));
    }
    void convert(AVFrame* src){
        AVFrame* dst=av_frame_alloc();
        if(!dst)exit(2);
        check(av_hwframe_get_buffer(pool,dst,0),"NV12 surface");
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC input{};
        input.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
        input.Texture2D.ArraySlice=UINT(uintptr_t(src->data[1]));
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC output{};
        output.ViewDimension=D3D11_VPOV_DIMENSION_TEXTURE2D;
        Microsoft::WRL::ComPtr<ID3D11VideoProcessorInputView> iv;
        Microsoft::WRL::ComPtr<ID3D11VideoProcessorOutputView> ov;
        expect(dev->video_device->CreateVideoProcessorInputView((ID3D11Texture2D*)src->data[0],enumerator.Get(),&input,&iv));
        expect(dev->video_device->CreateVideoProcessorOutputView((ID3D11Texture2D*)dst->data[0],enumerator.Get(),&output,&ov));
        dev->lock(dev->lock_ctx);
        D3D11_VIDEO_PROCESSOR_COLOR_SPACE rgb{},yuv{};
        rgb.Nominal_Range=2;yuv.YCbCr_Matrix=1;yuv.Nominal_Range=1;
        auto vc=dev->video_context;
        vc->VideoProcessorSetStreamAutoProcessingMode(processor.Get(),0,FALSE);
        vc->VideoProcessorSetStreamColorSpace(processor.Get(),0,&rgb);
        vc->VideoProcessorSetOutputColorSpace(processor.Get(),&yuv);
        D3D11_VIDEO_PROCESSOR_STREAM stream{};stream.Enable=TRUE;stream.pInputSurface=iv.Get();
        auto hr=vc->VideoProcessorBlt(processor.Get(),ov.Get(),0,1,&stream);
        dev->unlock(dev->lock_ctx);
        expect(hr);
        dst->colorspace=AVCOL_SPC_BT709;dst->color_range=AVCOL_RANGE_MPEG;
        av_frame_unref(src);av_frame_move_ref(src,dst);av_frame_free(&dst);
    }
    ~Nv12(){av_buffer_unref(&pool);}
};
