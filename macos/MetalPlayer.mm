// Native SDR sink. Only compressed bytes travel through stdin.
#import <Cocoa/Cocoa.h>
#import <GameController/GameController.h>
#include <unistd.h>
#include <arpa/inet.h>
static uint32_t seqNo, posX, posY;
static uint8_t keys;
static bool emitInput, mouse, pad, absolute, mic, muted;
static bool enabledFlag(const char *name){const char *v=getenv(name);return v&&!strcmp(v,"1");}
static void installInput(NSWindow *window){
    const char *mode = getenv("STREAM_MOUSE");
    absolute=mode&&!strcmp(mode,"absolute");
    mouse=absolute||(mode&&!strcmp(mode,"relative"));
    pad=enabledFlag("STREAM_PAD");mic=enabledFlag("STREAM_MIC_GRANTED");
    emitInput=mouse||pad||mic;
    window.acceptsMouseMovedEvents=mouse;
    if(mic)window.title=@"Stream · Microfone ativo · F8 silencia";
    [NSEvent addLocalMonitorForEventsMatchingMask:(NSEventMaskKeyDown|NSEventMaskKeyUp|NSEventMaskMouseMoved|NSEventMaskLeftMouseDragged|NSEventMaskRightMouseDragged)
      handler:^NSEvent *(NSEvent *e){
        if(!window.isKeyWindow||e.window!=window)return e;
        if(e.type==NSEventTypeKeyDown||e.type==NSEventTypeKeyUp){
            bool down=e.type==NSEventTypeKeyDown;
            if(down&&e.keyCode==53){[window close];return nil;}
            if(mic&&down&&!e.isARepeat&&e.keyCode==100){
                muted=!muted;
                window.title=muted?@"Stream · Microfone silenciado":@"Stream · Microfone ativo · F8 silencia";
                return nil;
            }
            const unsigned short codes[]={13,0,1,2,49,14,3};
            if(mouse)for(int i=0;i<7;i++)if(e.keyCode==codes[i]){
                if(down)keys|=1<<i;else keys&=~(1<<i);
                return nil;
            }
        }else if(mouse&&!absolute){posX+=(int)round(e.deltaX);posY+=(int)round(e.deltaY);}
        return e;
    }];
}
// Convert local sensors to the same focus-bound relative pointer as the sticks.
static GCMotion *ownedMotion;
static void stopMotion(){
    if(ownedMotion){ownedMotion.sensorsActive=NO;ownedMotion=nil;}
}
static void extraInput(GCController *controller,uint8_t *packet,bool active){
    static __weak GCController *last;
    static double previous=0,fx=0,fy=0;
    static float tx=0,ty=0;
    static bool tracked=false;
    static const bool gyro=enabledFlag("STREAM_GYRO"), touch=enabledFlag("STREAM_TOUCHPAD");
    if(!gyro&&!touch)return;
    if(last!=controller||!active||!controller||absolute){
        stopMotion();last=controller;previous=0;tracked=false;fx=fy=0;
        if(!active||!controller||absolute)return;
    }
    double now=CACurrentMediaTime(),dt=previous?fmin(now-previous,.04):0;previous=now;
    GCMotion *motion=controller.motion;
    if(gyro&&motion&&motion.hasRotationRate){
        if(motion.sensorsRequireManualActivation&&!motion.sensorsActive){
            motion.sensorsActive=YES;ownedMotion=motion;
        }
        GCRotationRate r=motion.rotationRate;
        if(isfinite(r.y)&&fabs(r.y)>.025)fx-=fmax(-10.,fmin(10.,r.y))*dt*420;
        if(isfinite(r.x)&&fabs(r.x)>.025)fy-=fmax(-10.,fmin(10.,r.x))*dt*420;
    }
    GCExtendedGamepad *g=controller.extendedGamepad;
    if(touch&&[g isKindOfClass:GCDualShockGamepad.class]){
        GCDualShockGamepad *ds=(GCDualShockGamepad *)g;
        float x=ds.touchpadPrimary.xAxis.value,y=ds.touchpadPrimary.yAxis.value;
        bool contact=(x!=0||y!=0);
        if(contact&&tracked&&fabs(x-tx)<.5&&fabs(y-ty)<.5){
            fx+=(x-tx)*550;fy-=(y-ty)*550;
        }
        tracked=contact;tx=x;ty=y;
        if(ds.touchpadButton.pressed)packet[15]|=1;
        if(ds.touchpadSecondary.xAxis.value!=0||ds.touchpadSecondary.yAxis.value!=0)packet[15]|=2;
    }
    posX+=(int)fx;posY+=(int)fy;fx-=trunc(fx);fy-=trunc(fy);
}
static void sendInput(MTKView *view){
    if(!emitInput)return;
    uint8_t packet[24]={};
    bool active=view.window.isKeyWindow&&NSApp.active;
    if(!active)keys=0;
    packet[4]=10;packet[5]=keys;packet[14]=active;packet[17]=muted;
    if(active&&mouse){
        NSPoint pt=[view convertPoint:view.window.mouseLocationOutsideOfEventStream fromView:nil];
        if(NSPointInRect(pt,view.bounds))packet[15]=NSEvent.pressedMouseButtons&3;
        if(absolute){
            packet[16]=1;
            posX=fmin(65535,fmax(0,65535*pt.x/fmax(1,view.bounds.size.width)));
            posY=fmin(65535,fmax(0,65535*((view.isFlipped?pt.y:view.bounds.size.height-pt.y)/fmax(1,view.bounds.size.height))));
        }
    }
    if(pad)extraInput(GCController.controllers.firstObject,packet,active);
    if(active&&pad){
        GCExtendedGamepad *g=GCController.controllers.firstObject.extendedGamepad;
        if(g){
            float x=g.leftThumbstick.xAxis.value,y=g.leftThumbstick.yAxis.value;
            packet[5]|=(y>.3)|((x<-.3)<<1)|((y<-.3)<<2)|((x>.3)<<3)|(g.buttonA.pressed<<4)|(g.buttonX.pressed<<5)|(g.buttonY.pressed<<6);
            packet[15]|=g.rightTrigger.pressed|(g.leftTrigger.pressed<<1);
            if(!absolute){posX+=(int)(g.rightThumbstick.xAxis.value*12);posY-=(int)(g.rightThumbstick.yAxis.value*12);}
        }
    }
    uint32_t s=htonl(seqNo++),x=htonl(posX),y=htonl(posY);
    memcpy(packet,&s,4);memcpy(packet+6,&x,4);memcpy(packet+10,&y,4);
    if(write(STDOUT_FILENO,packet,sizeof packet)!=sizeof packet)emitInput=false;
}
#import <CoreImage/CoreImage.h>
#import <MetalKit/MetalKit.h>
#import <QuartzCore/CAMetalLayer.h>
#include <atomic>
#include <mutex>
#include <thread>
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/hwcontext.h>
}

static std::mutex gate;
static CVPixelBufferRef latest=nullptr;
static std::atomic_bool done=false;
static std::atomic_int failure=0;
static unsigned decoded=0, replaced=0, submitted=0;
static AVPixelFormat selectFormat(AVCodecContext *,const AVPixelFormat *list){
    for(;*list!=AV_PIX_FMT_NONE;++list)if(*list==AV_PIX_FMT_VIDEOTOOLBOX)return *list;
    return AV_PIX_FMT_NONE;
}
static void decode(bool mkv){
    AVFormatContext *container=nullptr;
    AVCodecContext *codec=nullptr;
    AVBufferRef *device=nullptr;
    AVFrame *frame=av_frame_alloc();
    AVPacket *packet=av_packet_alloc();
    AVDictionary *opts=nullptr;
    av_dict_set(&opts,"protocol_whitelist","pipe",0);
    av_dict_set(&opts,"probesize","65536",0);
    av_dict_set(&opts,"analyzeduration","100000",0);
    int result=[&]()->int{
        if(!packet||!frame)return 1;
        if(avformat_open_input(&container,"pipe:0",av_find_input_format(mkv?"matroska":"mpegts"),&opts)<0)return 2;
        if(avformat_find_stream_info(container,nullptr)<0)return 3;
        const AVCodec *decoder=nullptr;
        const int video=av_find_best_stream(container,AVMEDIA_TYPE_VIDEO,-1,-1,&decoder,0);
        if(video<0||!decoder)return 4;
        auto params=container->streams[video]->codecpar;
        if(params->codec_id!=AV_CODEC_ID_H264&&params->codec_id!=AV_CODEC_ID_HEVC&&params->codec_id!=AV_CODEC_ID_AV1)return 5;
        if(av_hwdevice_ctx_create(&device,AV_HWDEVICE_TYPE_VIDEOTOOLBOX,nullptr,nullptr,0)<0)return 6;
        codec=avcodec_alloc_context3(decoder);
        if(!codec||avcodec_parameters_to_context(codec,params)<0)return 7;
        codec->get_format=selectFormat;
        codec->hw_device_ctx=av_buffer_ref(device);
        codec->thread_count=1;
        codec->flags|=AV_CODEC_FLAG_LOW_DELAY;
        codec->max_pixels=8192LL*4320;
        if(!codec->hw_device_ctx||avcodec_open2(codec,decoder,nullptr)<0)return 8;
        for(;;){
            const int status=av_read_frame(container,packet);
            if(status<0&&status!=AVERROR_EOF)return 9;
            if(status>=0&&packet->stream_index!=video){av_packet_unref(packet);continue;}
            int rc=avcodec_send_packet(codec,status<0?nullptr:packet);
            av_packet_unref(packet);
            if(rc<0)return 10;
            while((rc=avcodec_receive_frame(codec,frame))>=0){
                if(frame->format!=AV_PIX_FMT_VIDEOTOOLBOX||!frame->data[3])return 11;
                if(frame->color_trc==AVCOL_TRC_SMPTE2084||frame->color_trc==AVCOL_TRC_ARIB_STD_B67)return 12;
                CVPixelBufferRef pixel=CVPixelBufferRetain((CVPixelBufferRef)frame->data[3]);
                av_frame_unref(frame);
                std::lock_guard<std::mutex> guard(gate);
                if(latest){CVPixelBufferRelease(latest);++replaced;}
                latest=pixel;++decoded;
            }
            if(rc!=AVERROR(EAGAIN)&&rc!=AVERROR_EOF)return 13;
            if(status<0)return 0;
        }
    }();
    av_dict_free(&opts);av_packet_free(&packet);av_frame_free(&frame);
    avcodec_free_context(&codec);av_buffer_unref(&device);avformat_close_input(&container);
    failure=result;done=true;
}

@interface Renderer : NSObject<MTKViewDelegate,NSWindowDelegate>
@property(strong) CIContext *context;
@property(strong) id<MTLCommandQueue> queue;
@end
@implementation Renderer
-(void)windowWillClose:(NSNotification*)notification{stopMotion();[NSApp terminate:nil];}
-(void)mtkView:(MTKView*)view drawableSizeWillChange:(CGSize)size{}
-(void)drawInMTKView:(MTKView*)view{
    sendInput(view);
    CVPixelBufferRef frame=nullptr;
    bool finished=done.load();
    {
        std::lock_guard<std::mutex> guard(gate);
        frame=latest;latest=nullptr;
    }
    if(!frame){
        if(finished){
            fprintf(stderr,"VideoToolbox decoded=%u submitted=%u superseded=%u status=%d\n",decoded,submitted,replaced,failure.load());
            if(failure||!submitted)exit(1);
            [NSApp terminate:nil];
        }
        return;
    }
    id<CAMetalDrawable> surface=view.currentDrawable;
    id<MTLCommandBuffer> commands=[self.queue commandBuffer];
    if(!surface||!commands){CVPixelBufferRelease(frame);return;}
    CIImage *source=[CIImage imageWithCVPixelBuffer:frame];
    CGRect bounds=CGRectMake(0,0,view.drawableSize.width,view.drawableSize.height);
    CGFloat scale=MIN(bounds.size.width/source.extent.size.width,bounds.size.height/source.extent.size.height);
    CIImage *scaled=[source imageByApplyingTransform:CGAffineTransformMakeScale(scale,scale)];
    CIImage *center=[scaled imageByApplyingTransform:CGAffineTransformMakeTranslation(
        (bounds.size.width-scaled.extent.size.width)/2,(bounds.size.height-scaled.extent.size.height)/2)];
    CIImage *out=[center imageByCompositingOverImage:[CIImage imageWithColor:[CIColor colorWithRed:0 green:0 blue:0]]];
    CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    [self.context render:out toMTLTexture:surface.texture commandBuffer:commands bounds:bounds colorSpace:space];
    CGColorSpaceRelease(space);
    [commands addCompletedHandler:^(id<MTLCommandBuffer> buffer){CVPixelBufferRelease(frame);}];
    [commands presentDrawable:surface];[commands commit];++submitted;
}
@end
int main(){
    @autoreleasepool{
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        id<MTLDevice> gpu=MTLCreateSystemDefaultDevice();
        if(!gpu)return 1;
        NSRect rect=NSMakeRect(0,0,960,540);
        NSWindow *window=[[NSWindow alloc] initWithContentRect:rect
            styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable
            backing:NSBackingStoreBuffered defer:NO];
        MTKView *view=[[MTKView alloc] initWithFrame:rect device:gpu];
        view.framebufferOnly=NO;
        view.autoResizeDrawable=YES;
        view.preferredFramesPerSecond=MAX(60,NSScreen.mainScreen.maximumFramesPerSecond);
        __attribute__((objc_precise_lifetime)) Renderer *renderer=[Renderer new];
        renderer.queue=[gpu newCommandQueue];
        renderer.context=[CIContext contextWithMTLDevice:gpu options:@{kCIContextCacheIntermediates:@NO}];
        view.delegate=renderer;window.delegate=renderer;window.contentView=view;
        window.title=@"Stream · Metal";installInput(window);[window center];[window makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES];
        std::thread(decode,getenv("STREAM_CONTAINER_MKV")!=nullptr).detach();
        [NSApp run];
    }
}

