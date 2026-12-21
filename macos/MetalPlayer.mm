#import <MetalKit/MetalKit.h>
#include "VideoLayout.h"
// Native SDR sink. Only compressed bytes travel through stdin.
#import <Cocoa/Cocoa.h>
#import <GameController/GameController.h>
#include <unistd.h>
#include <arpa/inet.h>
static uint32_t seqNo, posX, posY;
static uint8_t keys;
static CGSize videoSize;
static void sendInput(MTKView *view, NSEvent *event=nullptr);
static bool emitInput, mouse, pad, absolute, mic, muted;
static bool enabledFlag(const char *name){const char *v=getenv(name);return v&&!strcmp(v,"1");}
#include "DesktopInput.h"
static void installInput(NSWindow *window){
    desktopInput=enabledFlag("STREAM_DESKTOP_INPUT");
    const char *mode = getenv("STREAM_MOUSE");
    absolute=mode&&!strcmp(mode,"absolute");
    mouse=absolute||(mode&&!strcmp(mode,"relative"));
    pad=!desktopInput&&enabledFlag("STREAM_PAD");mic=enabledFlag("STREAM_MIC_GRANTED");
    emitInput=mouse||pad||mic;
    window.acceptsMouseMovedEvents=mouse;
    if(mic)window.title=@"Stream · Microfone ativo · F8 silencia";
    if(desktopInput){inputTitle(window);commandMenu();}
    [NSEvent addLocalMonitorForEventsMatchingMask:(NSEventMaskScrollWheel|NSEventMaskOtherMouseDown|NSEventMaskOtherMouseUp|NSEventMaskOtherMouseDragged|NSEventMaskFlagsChanged|NSEventMaskKeyDown|NSEventMaskKeyUp|NSEventMaskMouseMoved|NSEventMaskLeftMouseDragged|NSEventMaskRightMouseDragged|NSEventMaskLeftMouseDown|NSEventMaskLeftMouseUp|NSEventMaskRightMouseDown|NSEventMaskRightMouseUp)
      handler:^NSEvent *(NSEvent *e){
        if(!NSApp.active||!window.isKeyWindow||e.window!=window)return e;
        if(e.type==NSEventTypeKeyDown||e.type==NSEventTypeKeyUp||e.type==NSEventTypeFlagsChanged){
            if(desktopInput)return desktopKey(window,e)?nil:e;
            if(e.type==NSEventTypeFlagsChanged)return e;
            bool down=e.type==NSEventTypeKeyDown;
            const auto local=NSEventModifierFlagControl|NSEventModifierFlagOption|NSEventModifierFlagShift;
            if(down&&!e.isARepeat&&e.keyCode==31&&(e.modifierFlags&local)==local){
                toggleOverlayState();
                return nil;
            }
            if(down&&e.keyCode==53){[window close];return nil;}
            if(mic&&down&&!e.isARepeat&&e.keyCode==100){
                muted=!muted;
                window.title=muted?@"Stream · Microfone silenciado":@"Stream · Microfone ativo · F8 silencia";
                return nil;
            }
            const unsigned short codes[]={13,0,1,2,49,14,3};
            if(mouse)for(int i=0;i<7;i++)if(e.keyCode==codes[i]){
                if(!down)keys&=~(1<<i);
                else if(!e.isARepeat)keys|=1<<i;
                return nil;
            }
        }else if(paused){return e;}
        else if(e.type==NSEventTypeScrollWheel){
            if(desktopInput){sendInput((MTKView*)window.contentView);wheel(e);}
        }else if(e.type==NSEventTypeOtherMouseDown||e.type==NSEventTypeOtherMouseUp||e.type==NSEventTypeLeftMouseDown||e.type==NSEventTypeLeftMouseUp||
                 e.type==NSEventTypeRightMouseDown||e.type==NSEventTypeRightMouseUp){
            if(mouse)sendInput((MTKView*)window.contentView,e);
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
static void sendInput(MTKView *view,NSEvent *event){
    if(!emitInput)return;
    uint8_t packet[24]={};
    bool active=view.window.isKeyWindow&&NSApp.active&&!paused;
    if(desktopInput&&!event){
        keyReport(active?3:2);
        padsInput(active);
    }
    if(!active)keys=0;
    packet[4]=10;packet[5]=keys;packet[14]=active;packet[17]=muted;
    if(active&&mouse){
        NSPoint pt=[view convertPoint:(event?event.locationInWindow:view.window.mouseLocationOutsideOfEventStream) fromView:nil];
        NSRect image=view.bounds;
        if(absolute){
            packet[16]=1;
            image=videoRect(view.bounds,videoSize);
        }
        if(grabbed||NSPointInRect(pt,image)){
            unsigned buttons=NSEvent.pressedMouseButtons&31;
            if(event&&event.buttonNumber>=0&&event.buttonNumber<5){
                unsigned bit=1u<<event.buttonNumber;
                if(event.type==NSEventTypeLeftMouseDown||event.type==NSEventTypeRightMouseDown||event.type==NSEventTypeOtherMouseDown)buttons|=bit;
                else buttons&=~bit;
            }
            packet[15]=buttons&3;
            if(desktopInput)packet[18]=buttons&28;
            if(absolute){
                posX=round(65535*(pt.x-NSMinX(image))/image.size.width);
                CGFloat y=(pt.y-NSMinY(image))/image.size.height;
                posY=round(65535*(view.isFlipped?y:1-y));
            }
        }else if(absolute){packet[14]=0;packet[5]=0;}
    }
    if(pad){
        GCController *controller=GCController.controllers.firstObject;
        extraInput(controller,packet,active);
        simplePad(active?controller.extendedGamepad:nil,packet);
    }
    uint32_t s=htonl(seqNo++),x=htonl(posX),y=htonl(posY);
    memcpy(packet,&s,4);memcpy(packet+6,&x,4);memcpy(packet+10,&y,4);
    if(write(STDOUT_FILENO,packet,sizeof packet)!=sizeof packet)emitInput=false;
}
#import <CoreImage/CoreImage.h>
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
// Bound pending work to a single display interval. Keep one short burst pair
// while the main thread is busy, never a growing queue of old frames.
static CVPixelBufferRef latest=nullptr, prior=nullptr;
static CFTimeInterval latestAt=0, priorAt=0;
static std::atomic_bool drawPending=false;
static bool drawingOnArrival=false;

static void requestDraw(MTKView *view) {
    if(drawPending.exchange(true))return;
    dispatch_async(dispatch_get_main_queue(), ^{
        drawPending=false;
        {
            std::lock_guard<std::mutex> guard(gate);
            if(!latest)return;
        }
        drawingOnArrival=true;
        [view draw];
        drawingOnArrival=false;
    });
}
static std::atomic_bool done=false;
static std::atomic_int failure=0;
static unsigned decoded=0, replaced=0, submitted=0, unavailable=0;
static std::atomic_uint completed{0}, gpuErrors{0};
static std::atomic<uint64_t> streamBytes{0};
static std::atomic<uint32_t> decodeUsEma{0};
static std::atomic<int> activeCodecId{0};
static std::atomic<bool> activeHdr{false};
static bool closed=false;
// Consumes the decoder's retained reference, even when close races delivery.
static bool enqueueFrame(CVPixelBufferRef pixel){
    std::lock_guard<std::mutex> guard(gate);
    if(closed){CVPixelBufferRelease(pixel);return false;}
    if(prior){CVPixelBufferRelease(prior);++replaced;}
    prior=latest;priorAt=latestAt;
    latest=pixel;latestAt=CACurrentMediaTime();++decoded;
    return true;
}
static void closeFrames(){
    std::lock_guard<std::mutex> guard(gate);
    closed=true;
    if(prior){CVPixelBufferRelease(prior);prior=nullptr;++replaced;}
    if(latest){CVPixelBufferRelease(latest);latest=nullptr;++replaced;}
}
static unsigned redraws=0;
static std::atomic_uint redrawn{0};
static AVPixelFormat selectFormat(AVCodecContext *,const AVPixelFormat *list){
    for(;*list!=AV_PIX_FMT_NONE;++list)if(*list==AV_PIX_FMT_VIDEOTOOLBOX)return *list;
    return AV_PIX_FMT_NONE;
}
static void decode(bool mkv, MTKView *view){
    const bool reportFormat=enabledFlag("STREAM_VIDEO_FORMATS");
    OSType lastFormat=0;
    size_t lastWidth=0,lastHeight=0;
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
        // MPEG-TS PMT or Matroska headers usually identify the decoder already.
        // Probe only when needed, so discovery does not buffer a burst at startup.
        const AVCodec *decoder=nullptr;
        int video=av_find_best_stream(container,AVMEDIA_TYPE_VIDEO,-1,-1,&decoder,0);
        if(video<0||!decoder){
            if(avformat_find_stream_info(container,nullptr)<0)return 3;
            video=av_find_best_stream(container,AVMEDIA_TYPE_VIDEO,-1,-1,&decoder,0);
            if(video<0||!decoder)return 4;
        }
        auto params=container->streams[video]->codecpar;
        if(params->codec_id!=AV_CODEC_ID_H264&&params->codec_id!=AV_CODEC_ID_HEVC&&params->codec_id!=AV_CODEC_ID_AV1)return 5;
        activeCodecId.store(params->codec_id,std::memory_order_relaxed);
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
            if(status>=0&&packet->size>0)streamBytes.fetch_add(uint64_t(packet->size),std::memory_order_relaxed);
            const CFTimeInterval decStart=CACurrentMediaTime();
            int rc=avcodec_send_packet(codec,status<0?nullptr:packet);
            av_packet_unref(packet);
            if(rc<0)return 10;
            while((rc=avcodec_receive_frame(codec,frame))>=0){
                if(frame->format!=AV_PIX_FMT_VIDEOTOOLBOX||!frame->data[3])return 11;
                const uint32_t us=(uint32_t)fmin(500000.0,fmax(0.0,(CACurrentMediaTime()-decStart)*1e6));
                const uint32_t prevUs=decodeUsEma.load(std::memory_order_relaxed);
                decodeUsEma.store(prevUs?(prevUs*7+us*3)/10:us,std::memory_order_relaxed);
                const bool hdr=frame->color_trc==AVCOL_TRC_SMPTE2084||frame->color_trc==AVCOL_TRC_ARIB_STD_B67;
                activeHdr.store(hdr,std::memory_order_relaxed);
                if(hdr && !CVBufferHasAttachment((CVPixelBufferRef)frame->data[3],kCVImageBufferTransferFunctionKey)){
                    CVBufferSetAttachment((CVPixelBufferRef)frame->data[3],kCVImageBufferTransferFunctionKey,
                        frame->color_trc==AVCOL_TRC_SMPTE2084?kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ:kCVImageBufferTransferFunction_ITU_R_2100_HLG,kCVAttachmentMode_ShouldPropagate);
                }
                CVPixelBufferRef pixel=CVPixelBufferRetain((CVPixelBufferRef)frame->data[3]);
                if(reportFormat){
                    const OSType format=CVPixelBufferGetPixelFormatType(pixel);
                    const size_t width=CVPixelBufferGetWidth(pixel),height=CVPixelBufferGetHeight(pixel);
                    if(format!=lastFormat||width!=lastWidth||height!=lastHeight){
                        const bool chroma=CVPixelBufferGetPlaneCount(pixel)>1;
                        fprintf(stderr,"Metal surface=%08x size=%zux%zu chroma=%zux%zu\n",
                            unsigned(format),width,height,
                            chroma?CVPixelBufferGetWidthOfPlane(pixel,1):size_t(0),
                            chroma?CVPixelBufferGetHeightOfPlane(pixel,1):size_t(0));
                        lastFormat=format;lastWidth=width;lastHeight=height;
                    }
                }
                av_frame_unref(frame);
                if(!enqueueFrame(pixel))return 0;
                requestDraw(view);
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
@property(strong) CIImage *lastImage;
@property BOOL needsRedraw;
@property(strong) CIContext *context;
@property(strong) id<MTLCommandQueue> queue;
@end
@implementation Renderer
-(void)windowDidResignKey:(NSNotification*)notification{
    keys=0;
    if(pad){extraInput(nil,nullptr,false);simplePad(nil,nullptr);}
    if(desktopInput){resetDesktop();padsInput(false);inputTitle(notification.object);}
}
-(void)windowWillClose:(NSNotification*)notification{closeFrames();self.lastImage=nil;if(desktopInput){resetDesktop();padsInput(false);}stopMotion();[NSApp terminate:nil];}
-(void)mtkView:(MTKView*)view drawableSizeWillChange:(CGSize)size{
    if(size.width>0 && size.height>0)self.needsRedraw=YES;
}
-(void)drawInMTKView:(MTKView*)view{
    // Only display ticks drive mouse/gamepad polling. A decoder burst must not
    // multiply relative motion or key heartbeats.
    if(!drawingOnArrival)sendInput(view);
    [self drawVideo:view offscreen:nil];
}
-(void)drawVideo:(MTKView*)view offscreen:(id<MTLTexture>)target{
    if((submitted-completed.load())+(redraws-redrawn.load())>=2)return;
    CVPixelBufferRef frame=nullptr;
    bool more=false;
    bool finished=done.load();
    {
        std::lock_guard<std::mutex> guard(gate);
        if(prior && CACurrentMediaTime()-priorAt>1.0/60){
            CVPixelBufferRelease(prior);prior=nullptr;++replaced;
        }
        if(prior){frame=prior;prior=nullptr;more=true;}
        else {frame=latest;latest=nullptr;}
    }
    if(!frame){
        if(finished){
            // Keep pumping the run loop until the last pixel buffer is released.
            if(completed.load()!=submitted||redrawn.load()!=redraws)return;
            self.lastImage=nil;
            fprintf(stderr,"VideoToolbox decoded=%u submitted=%u superseded=%u status=%d completed=%u unavailable=%u gpuErrors=%u\n",
                decoded,submitted,replaced,failure.load(),completed.load(),unavailable,gpuErrors.load());
            if(failure||!submitted||gpuErrors||decoded!=submitted+replaced+unavailable)exit(1);
            [NSApp terminate:nil];
            return;
        }
        if(!self.needsRedraw||!self.lastImage)return;
    }
    id<CAMetalDrawable> surface=target?nil:view.currentDrawable;
    id<MTLTexture> texture=target?:surface.texture;
    id<MTLCommandBuffer> commands=[self.queue commandBuffer];
    if(!texture||!commands){
        if(frame){++unavailable;CVPixelBufferRelease(frame);}
        return;
    }
    // A paused stream may have no new frame after a backing scale change.
    if(frame)self.lastImage=[CIImage imageWithCVPixelBuffer:frame options:@{kCIImageToneMapHDRtoSDR:@YES}];
    CIImage *source=self.lastImage;
    self.needsRedraw=NO;
    videoSize=source.extent.size;
    static CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    renderVideo(self.context,source,texture,commands,space);
    [commands addCompletedHandler:^(id<MTLCommandBuffer> buffer){
        if(buffer.status!=MTLCommandBufferStatusCompleted)++gpuErrors;
        (void)source; // Keep the cached image alive through GPU completion.
        if(frame){CVPixelBufferRelease(frame);++completed;}
        else ++redrawn;
    }];
    if(surface)[commands presentDrawable:surface];
    if(frame)++submitted;else ++redraws;
    [commands commit];
    if(more)requestDraw(view);
}
@end

enum class OverlayHealth : int { Good = 0, Warn = 1, Bad = 2 };

struct NetTelemetry {
    bool valid = false;
    double rttMs = 0;
    uint32_t kbps = 0;
    uint32_t delivered = 0;
    uint32_t lost = 0;
    uint32_t recovered = 0;
    uint32_t nacks = 0;
    uint32_t late = 0;
};

struct OverlaySnapshot {
    int codecId = 0;
    int width = 0;
    int height = 0;
    bool hdr = false;
    double rxFps = 0;
    double renderFps = 0;
    double bitrateKbps = 0;
    double decodeMs = 0;
    unsigned superseded = 0;
    unsigned supersededDelta = 0;
    unsigned unavailable = 0;
    unsigned gpuErrors = 0;
    NetTelemetry net{};
};

static const char *overlayCodecName(int id) {
    if (id == AV_CODEC_ID_HEVC) return "HEVC";
    if (id == AV_CODEC_ID_AV1) return "AV1";
    if (id == AV_CODEC_ID_H264) return "H.264";
    return "VideoToolbox";
}

static double overlayLossPercent(const NetTelemetry &net) {
    if (!net.valid) return 0.0;
    const double total = double(net.delivered) + double(net.lost);
    return total > 0.0 ? (double(net.lost) * 100.0 / total) : 0.0;
}

static OverlayHealth overlayHealth(const OverlaySnapshot &s) {
    const double loss = overlayLossPercent(s.net);
    if (s.gpuErrors > 0 || (s.net.valid && (loss >= 2.0 || s.net.rttMs >= 80.0)) || s.decodeMs >= 16.0)
        return OverlayHealth::Bad;
    if ((s.net.valid && (loss >= 0.5 || s.net.rttMs >= 35.0)) || s.decodeMs >= 8.0 || s.supersededDelta >= 5)
        return OverlayHealth::Warn;
    return OverlayHealth::Good;
}

static NSString *formatOverlayKbps(double kbps) {
    if (kbps <= 0.5) return @"—";
    if (kbps >= 1000.0) return [NSString stringWithFormat:@"%.1f Mbps", kbps / 1000.0];
    return [NSString stringWithFormat:@"%.0f kbps", kbps];
}

static NSString *formatOverlayLines(const OverlaySnapshot &s) {
    NSString *res = (s.width > 0 && s.height > 0)
        ? [NSString stringWithFormat:@"%d×%d", s.width, s.height]
        : @"aguardando";
    NSString *rate = formatOverlayKbps(s.net.valid && s.net.kbps > 0 ? double(s.net.kbps) : s.bitrateKbps);
    NSString *dec = s.decodeMs > 0.005 ? [NSString stringWithFormat:@"%.1f ms", s.decodeMs] : @"—";
    NSMutableArray<NSString *> *lines = [NSMutableArray array];
    [lines addObject:[NSString stringWithFormat:@"STREAM  ·  %s  ·  %@  ·  %@  ·  Metal",
        overlayCodecName(s.codecId), res, s.hdr ? @"HDR" : @"SDR"]];
    [lines addObject:[NSString stringWithFormat:@"FPS     %.1f rx  ·  %.1f tela", s.rxFps, s.renderFps]];
    [lines addObject:[NSString stringWithFormat:@"Taxa    %@  ·  Dec %@", rate, dec]];
    if (s.net.valid) {
        [lines addObject:[NSString stringWithFormat:@"Rede    %.1f ms RTT  ·  Perda %.1f%%  ·  FEC %u  ·  NACK %u",
            s.net.rttMs, overlayLossPercent(s.net), s.net.recovered, s.net.nacks]];
    }
    [lines addObject:[NSString stringWithFormat:@"Fila    Subst %u  ·  Indisp %u  ·  GPU %u",
        s.superseded, s.unavailable, s.gpuErrors]];
    [lines addObject:@"Ctrl+Alt+Shift+O alterna overlay"];
    return [lines componentsJoinedByString:@"\n"];
}

static bool parseNetTelemetry(const uint8_t *buf, size_t len, NetTelemetry &out) {
    if (len != 28) return false;
    auto u32 = [&](size_t off) -> uint32_t {
        uint32_t raw = 0;
        memcpy(&raw, buf + off, 4);
        return ntohl(raw);
    };
    out.valid = true;
    out.rttMs = double(u32(0)) / 1000.0;
    out.kbps = u32(4);
    out.delivered = u32(8);
    out.lost = u32(12);
    out.recovered = u32(16);
    out.nacks = u32(20);
    out.late = u32(24);
    return true;
}

@interface OverlayHUDView : NSView
@property(strong) NSView *dot;
@property(strong) NSTextField *label;
-(void)applySnapshot:(const OverlaySnapshot &)snapshot;
@end

@implementation OverlayHUDView
-(instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.translatesAutoresizingMaskIntoConstraints = NO;
    self.wantsLayer = YES;
    self.layer.backgroundColor = [[NSColor colorWithSRGBRed:0.043 green:0.059 blue:0.090 alpha:0.80] CGColor];
    self.layer.cornerRadius = 10;
    self.layer.borderWidth = 1;
    self.layer.borderColor = [[NSColor colorWithWhite:1.0 alpha:0.15] CGColor];

    _dot = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 8, 8)];
    _dot.translatesAutoresizingMaskIntoConstraints = NO;
    _dot.wantsLayer = YES;
    _dot.layer.cornerRadius = 4;
    _dot.layer.backgroundColor = [[NSColor colorWithSRGBRed:0.43 green:0.90 blue:0.67 alpha:1.0] CGColor];
    [self addSubview:_dot];

    _label = [NSTextField wrappingLabelWithString:@"STREAM  ·  Metal\nAguardando vídeo…"];
    _label.translatesAutoresizingMaskIntoConstraints = NO;
    _label.editable = NO;
    _label.selectable = NO;
    _label.bezeled = NO;
    _label.drawsBackground = NO;
    _label.font = [NSFont monospacedSystemFontOfSize:11.5 weight:NSFontWeightMedium];
    _label.textColor = [NSColor colorWithWhite:0.96 alpha:0.96];
    [self addSubview:_label];

    [NSLayoutConstraint activateConstraints:@[
        [_dot.widthAnchor constraintEqualToConstant:8],
        [_dot.heightAnchor constraintEqualToConstant:8],
        [_dot.leadingAnchor constraintEqualToAnchor:self.leadingAnchor constant:11],
        [_dot.topAnchor constraintEqualToAnchor:self.topAnchor constant:13],
        [_label.leadingAnchor constraintEqualToAnchor:_dot.trailingAnchor constant:8],
        [_label.trailingAnchor constraintEqualToAnchor:self.trailingAnchor constant:-12],
        [_label.topAnchor constraintEqualToAnchor:self.topAnchor constant:9],
        [_label.bottomAnchor constraintEqualToAnchor:self.bottomAnchor constant:-9]
    ]];
    return self;
}
-(NSView *)hitTest:(NSPoint)point {
    (void)point;
    return nil;
}
-(void)applySnapshot:(const OverlaySnapshot &)snapshot {
    const OverlayHealth h = overlayHealth(snapshot);
    NSColor *tone = h == OverlayHealth::Bad
        ? [NSColor colorWithSRGBRed:1.0 green:0.42 blue:0.42 alpha:1.0]
        : (h == OverlayHealth::Warn
            ? [NSColor colorWithSRGBRed:1.0 green:0.82 blue:0.40 alpha:1.0]
            : [NSColor colorWithSRGBRed:0.43 green:0.90 blue:0.67 alpha:1.0]);
    _dot.layer.backgroundColor = tone.CGColor;
    _label.stringValue = formatOverlayLines(snapshot);
}
@end
#ifndef STREAM_METAL_TEST
static OverlayHUDView *overlayHud = nil;
static NetTelemetry latestNet{};
static void drainStatsSocket() {
    static const char *value = getenv("STREAM_STATS_FD");
    static int fd = value ? atoi(value) : -1;
    if (fd < 3) return;
    uint8_t buf[28];
    for (int i = 0; i < 16 && recv(fd, buf, sizeof(buf), MSG_DONTWAIT) == 28; ++i) {
        parseNetTelemetry(buf, sizeof(buf), latestNet);
    }
}
static void syncOverlayVisibility() {
    if (overlayHud) overlayHud.hidden = !overlayVisible;
}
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
        window.title=@"Stream · Metal";installInput(window);

        overlayVisible = enabledFlag("STREAM_OVERLAY");
        overlayHud = [[OverlayHUDView alloc] initWithFrame:NSZeroRect];
        overlayHud.hidden = !overlayVisible;
        [view addSubview:overlayHud];
        [NSLayoutConstraint activateConstraints:@[
            [overlayHud.topAnchor constraintEqualToAnchor:view.topAnchor constant:12],
            [overlayHud.leadingAnchor constraintEqualToAnchor:view.leadingAnchor constant:12]
        ]];
        onOverlayToggle = syncOverlayVisibility;

        __block CFTimeInterval prevTick = CACurrentMediaTime();
        __block unsigned prevDecoded = 0, prevCompleted = 0, prevSuperseded = 0;
        __block uint64_t prevBytes = 0;
        [NSTimer scheduledTimerWithTimeInterval:1.0 repeats:YES block:^(NSTimer * _Nonnull) {
            drainStatsSocket();
            const CFTimeInterval now = CACurrentMediaTime();
            const double dt = fmax(0.25, now - prevTick);
            unsigned curDecoded = 0, curSuperseded = 0;
            {
                std::lock_guard<std::mutex> guard(gate);
                curDecoded = decoded;
                curSuperseded = replaced;
            }
            const unsigned curCompleted = completed.load(std::memory_order_relaxed);
            const uint64_t curBytes = streamBytes.load(std::memory_order_relaxed);
            OverlaySnapshot snap{};
            snap.codecId = activeCodecId.load(std::memory_order_relaxed);
            snap.width = int(videoSize.width);
            snap.height = int(videoSize.height);
            snap.hdr = activeHdr.load(std::memory_order_relaxed);
            snap.rxFps = double(curDecoded - prevDecoded) / dt;
            snap.renderFps = double(curCompleted - prevCompleted) / dt;
            snap.bitrateKbps = double(curBytes - prevBytes) * 8.0 / (dt * 1000.0);
            snap.decodeMs = double(decodeUsEma.load(std::memory_order_relaxed)) / 1000.0;
            snap.superseded = curSuperseded;
            snap.supersededDelta = curSuperseded - prevSuperseded;
            snap.unavailable = unavailable;
            snap.gpuErrors = gpuErrors.load(std::memory_order_relaxed);
            snap.net = latestNet;
            prevTick = now;
            prevDecoded = curDecoded;
            prevCompleted = curCompleted;
            prevSuperseded = curSuperseded;
            prevBytes = curBytes;
            if (overlayVisible && overlayHud) [overlayHud applySnapshot:snap];
        }];

        [window center];[window makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES];
        std::thread(decode,getenv("STREAM_CONTAINER_MKV")!=nullptr,view).detach();
        [NSApp run];
    }
}

#endif
