#define STREAM_METAL_TEST 1
#include "MetalPlayer.mm"
#include <cassert>

static std::atomic_uint released{0};
static void recycle(void *,const void *bytes){
    free((void*)bytes);
    ++released;
}
static CVPixelBufferRef white(){
    CVPixelBufferRef pixel=nullptr;
    void *bytes=malloc(64*32*4);
    memset(bytes,255,64*32*4);
    assert(CVPixelBufferCreateWithBytes(nullptr,64,32,kCVPixelFormatType_32BGRA,
        bytes,64*4,recycle,nullptr,nullptr,&pixel)==kCVReturnSuccess);
    return pixel;
}
static void draw(Renderer *renderer,unsigned w,unsigned h){
    auto descriptor=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
        width:w height:h mipmapped:NO];
    descriptor.storageMode=MTLStorageModeShared;
    descriptor.usage=MTLTextureUsageShaderRead|MTLTextureUsageShaderWrite|MTLTextureUsageRenderTarget;
    id<MTLTexture> target=[renderer.queue.device newTextureWithDescriptor:descriptor];
    assert(target);
    [renderer drawVideo:nil offscreen:target];
    for(int i=0;i<5000&&(completed!=submitted||redrawn!=redraws);++i)usleep(1000);
    assert(!gpuErrors&&completed==submitted&&redrawn==redraws);
    auto sample=[&](unsigned y){
        unsigned char pixel[4]={};
        [target getBytes:pixel bytesPerRow:4 fromRegion:MTLRegionMake2D(w/2,y,1,1) mipmapLevel:0];
        assert(pixel[3]==255);
        return pixel[0];
    };
    assert(sample(h/2)>240);
    if(h>w/2)assert(sample(2)<10);
    else assert(sample(2)>240);
}
int main(){
    @autoreleasepool{
        id<MTLDevice> gpu=MTLCreateSystemDefaultDevice();
        Renderer *renderer=[Renderer new];
        MTKView *view=[[MTKView alloc] initWithFrame:NSMakeRect(0,0,128,64) device:gpu];
        view.paused=YES;
        renderer.queue=[gpu newCommandQueue];
        renderer.context=[CIContext contextWithMTLDevice:gpu options:@{kCIContextCacheIntermediates:@NO}];
        for(int i=0;i<100;++i)assert(enqueueFrame(white()));
        assert(released==99&&replaced==99);
        draw(renderer,128,64);
        assert(released==99&&submitted==1);
        for(CGSize size : {CGSizeMake(256,128),CGSizeMake(128,256),CGSizeMake(128,128)}){
            [renderer mtkView:view drawableSizeWillChange:size];
            [renderer drawVideo:nil offscreen:nil];
            assert(renderer.needsRedraw);
            draw(renderer,size.width,size.height);
            assert(!renderer.needsRedraw);
        }
        assert(redrawn==3&&submitted==1&&!unavailable);
        assert(enqueueFrame(white()));
        [renderer drawVideo:nil offscreen:nil];
        assert(unavailable==1);
        assert(enqueueFrame(white())&&enqueueFrame(white()));
        closeFrames();
        assert(!enqueueFrame(white())&&!latest);
        assert(decoded==replaced+submitted+unavailable);
        [renderer clearLastFrame];
        [renderer.context clearCaches];

        // Stage statistics cover the whole session (they used to stop at 4096 samples).
        StageHistogram hist;
        for(int i=0;i<20000;++i)hist.add(i<19000?1.0:50.0);
        assert(hist.count==20000&&fabs(hist.avg()-3.45)<0.01);
        assert(hist.percentile(50)<1.2&&hist.percentile(95)<1.2&&hist.percentile(99)>=50.0&&hist.peak==50.0);
        hist.add(500.0);
        assert(hist.peak==500.0&&hist.percentile(100)==500.0);
        StageStats stats;
        stats.maybePrintWindow(10.0,0);
        for(int i=0;i<6000;++i){
            const double t=10.0+i/100.0;
            stats.recordDecode(2.0,t);
            stats.recordQueueAndRender(1.0,3.0,t);
        }
        assert(fabs(StageStats::rate(stats.decodeAll,stats.firstDecodeAt,stats.lastDecodeAt)-100.0)<0.01);
        stats.maybePrintWindow(69.0,5);
        assert(stats.decodeWin.count==6000);
        stats.maybePrintWindow(70.0,5);
        assert(stats.decodeWin.count==0&&stats.decodeAll.count==6000&&stats.windowSuperseded==5);

        // Verify client cursor suppression and hardware cursor sync mode rules.
        CGRect bounds=CGRectMake(0,0,1000,800);
        CGSize vid=CGSizeMake(1920,1080); // letterboxed inside 1000x800
        assert(shouldHideClientCursor(bounds,vid,CGPointMake(500,400),true,false,true,true,false));
        assert(!shouldHideClientCursor(bounds,vid,CGPointMake(500,10),true,false,true,true,false)); // letterbox bar
        assert(!shouldHideClientCursor(bounds,vid,CGPointMake(500,400),true,true,true,true,false)); // paused
        assert(!shouldHideClientCursor(bounds,vid,CGPointMake(500,400),true,false,false,true,false)); // unfocused
        assert(!shouldHideClientCursor(bounds,vid,CGPointMake(500,400),false,false,true,true,false)); // mouse off
        assert(shouldHideClientCursor(bounds,vid,CGPointMake(500,10),true,false,true,true,true)); // grabbed

        assert(resolveClientCursorMode(bounds,vid,CGPointMake(500,400),true,false,true,true,false,false,true)==CursorDisplayMode::Invisible);
        assert(resolveClientCursorMode(bounds,vid,CGPointMake(500,400),true,false,true,true,false,true,true)==CursorDisplayMode::SyncedHost);
        assert(resolveClientCursorMode(bounds,vid,CGPointMake(500,400),true,false,true,true,false,true,false)==CursorDisplayMode::Invisible);
        assert(resolveClientCursorMode(bounds,vid,CGPointMake(500,400),true,false,true,true,true,true,true)==CursorDisplayMode::Invisible);
        assert(resolveClientCursorMode(bounds,vid,CGPointMake(500,400),true,true,true,true,false,true,true)==CursorDisplayMode::SystemArrow);
        assert(resolveClientCursorMode(bounds,vid,CGPointMake(500,400),true,false,false,true,false,true,true)==CursorDisplayMode::SystemArrow);
        assert(resolveClientCursorMode(bounds,vid,CGPointMake(500,10),true,false,true,true,false,true,true)==CursorDisplayMode::SystemArrow);

        // Verify CUR1 message parser (tags 1..4 + malformed bounds) and NSCursor builder.
        ParsedCursorMsg cm{};
        uint8_t activeMsg[]={1};
        uint8_t hideMsg[]={2};
        assert(parseCursorMessage(activeMsg,1,cm)&&cm.tag==1);
        assert(parseCursorMessage(hideMsg,1,cm)&&cm.tag==2);
        assert(!parseCursorMessage(activeMsg,2,cm));
        uint8_t useMsg[9]={3,1,2,3,4,5,6,7,8};
        assert(parseCursorMessage(useMsg,9,cm)&&cm.tag==3&&cm.hash==0x0807060504030201ULL);
        assert(!parseCursorMessage(useMsg,8,cm));
        std::vector<uint8_t> shapeMsg(21+32*32*4,0);
        shapeMsg[0]=4;
        shapeMsg[9]=32;shapeMsg[11]=32; // w=32, h=32
        shapeMsg[13]=8;shapeMsg[15]=4;  // hotX=8, hotY=4
        shapeMsg[17]=0x40;shapeMsg[18]=0x0B; // srcW=2880
        shapeMsg[19]=0x08;shapeMsg[20]=0x07; // srcH=1800
        for(size_t i=0;i<32*32;++i){shapeMsg[21+i*4]=200;shapeMsg[21+i*4+3]=128;}
        assert(parseCursorMessage(shapeMsg.data(),shapeMsg.size(),cm)&&cm.tag==4&&cm.width==32&&cm.height==32&&cm.hotX==8&&cm.hotY==4&&cm.srcW==2880&&cm.srcH==1800);
        shapeMsg[13]=32; // hotX out of bounds
        assert(!parseCursorMessage(shapeMsg.data(),shapeMsg.size(),cm));
        shapeMsg[13]=8;
        assert(!parseCursorMessage(shapeMsg.data(),shapeMsg.size()-1,cm));
        assert(parseCursorMessage(shapeMsg.data(),shapeMsg.size(),cm));
        NSCursor *synced=buildSyncedNSCursor(cm.rgba,cm.width,cm.height,cm.hotX,cm.hotY,0.5,0.5);
        assert(synced&&fabs(synced.image.size.width-16.0)<0.01&&fabs(synced.image.size.height-16.0)<0.01);
        assert(fabs(synced.hotSpot.x-4.0)<0.01&&fabs(synced.hotSpot.y-2.0)<0.01);

        // Verify Annex-B to AVCC/HVCC parser extracts parameter sets cleanly.
        const uint8_t hevcStream[]={
            0,0,0,1,0x40,0x01,0xaa,        // VPS (type 32)
            0,0,1,0x42,0x01,0xbb,0xcc,     // SPS (type 33)
            0,0,0,1,0x44,0x01,0xdd,        // PPS (type 34)
            0,0,0,1,0x46,0x01,0x00,        // AUD (type 35, skipped)
            0,0,0,1,0x26,0x01,0x11,0x22    // IDR (type 19)
        };
        std::vector<std::vector<uint8_t>> ps;
        std::vector<uint8_t> avcc;
        bool psChanged=false;
        assert(buildAvccFrame(2,hevcStream,sizeof(hevcStream),ps,psChanged,avcc));
        assert(psChanged&&ps.size()==3&&ps[0].size()==3&&ps[1].size()==4&&ps[2].size()==3);
        assert(avcc.size()==8&&avcc[3]==4&&avcc[4]==0x26&&avcc[7]==0x22);

        // AV1: keyframes by their sequence header, and when the hardware gives up.
        const uint8_t key[]={0x12,0x00,0x0a,0x01,0x00},delta[]={0x12,0x00,0x32,0x01,0x00},cut[]={0x12,0x05};
        assert(av1HasSequenceHeader(key,sizeof key)&&!av1HasSequenceHeader(delta,sizeof delta));
        assert(!av1HasSequenceHeader(cut,sizeof cut)&&!av1HasSequenceHeader(key,0));
        Av1Hardware never;
        assert(!never.failed(false,true,false)&&never.failed(false,true,true));
        Av1Hardware worked;
        assert(!worked.failed(true,false,true)&&!worked.failed(false,true,false));
        assert(!worked.failed(false,true,true)&&!worked.failed(false,false,true));
        assert(!worked.failed(true,false,false)&&worked.blindKeyframes==0);
        assert(!worked.failed(false,true,true)&&!worked.failed(false,true,true)&&worked.failed(false,true,true));

        // Verify Artemis HUD overlay formatting, telemetry parser, health states, and click-through hitTest.
        uint8_t packet[36]={};
        auto put32=[&](size_t off,uint32_t v){uint32_t be=htonl(v);memcpy(packet+off,&be,4);};
        put32(0,12400);put32(4,6200);put32(8,998);put32(12,2);put32(16,4);put32(20,1);put32(24,0);
        NetTelemetry net{};
        assert(!parseNetTelemetry(packet,28,net));
        assert(parseNetTelemetry(packet,36,net)&&net.valid&&!formatOverlayLimit(net));
        assert(fabs(net.rttMs-12.4)<0.01&&net.kbps==6200&&net.delivered==998&&net.lost==2&&net.recovered==4&&net.nacks==1);
        OverlaySnapshot snap{};
        snap.codecId=AV_CODEC_ID_HEVC;snap.width=1920;snap.height=1080;snap.hdr=true;snap.yuv444=true;snap.sessionMode="desktop";
        snap.rxFps=60.0;snap.renderFps=59.9;snap.decodeMs=1.4;snap.net=net;
        assert(overlayHealth(snap)==OverlayHealth::Good);
        NSString *text=formatOverlayLines(snap);
        assert([text containsString:@"HEVC"]&&[text containsString:@"1920×1080"]&&[text containsString:@"HDR"]);
        assert([text containsString:@"4:4:4"]&&[text containsString:@"Desktop"]);
        assert([text containsString:@"6.2 Mbps"]&&[text containsString:@"12.4 ms RTT"]&&[text containsString:@"FEC 4"]);

        assert(![text containsString:@"Limite"]);
        put32(28,21000);put32(32,53000);
        assert(parseNetTelemetry(packet,36,snap.net));
        assert([formatOverlayLines(snap) containsString:@"Limite  21.0 Mbps de 53.0 Mbps pela rede"]);
        put32(28,51000);
        assert(parseNetTelemetry(packet,36,snap.net)&&!formatOverlayLimit(snap.net));

        // Verify direct Metal shader supports biplanar YUV 4:4:4 ('444v').
        CVPixelBufferRef p444=nullptr;
        NSDictionary *attrs=@{(__bridge NSString *)kCVPixelBufferMetalCompatibilityKey:@YES,
                              (__bridge NSString *)kCVPixelBufferIOSurfacePropertiesKey:@{}};
        CVReturn cr444=CVPixelBufferCreate(kCFAllocatorDefault,64,32,'444v',(__bridge CFDictionaryRef)attrs,&p444);
        if(cr444==kCVReturnSuccess&&p444){
            CVPixelBufferLockBaseAddress(p444,0);
            uint8_t *yPlane=(uint8_t *)CVPixelBufferGetBaseAddressOfPlane(p444,0);
            size_t yStride=CVPixelBufferGetBytesPerRowOfPlane(p444,0);
            uint8_t *uvPlane=(uint8_t *)CVPixelBufferGetBaseAddressOfPlane(p444,1);
            size_t uvStride=CVPixelBufferGetBytesPerRowOfPlane(p444,1);
            for(size_t y=0;y<32;++y){memset(yPlane+y*yStride,235,64);memset(uvPlane+y*uvStride,128,128);}
            CVPixelBufferUnlockBaseAddress(p444,0);
            auto desc444=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:64 height:32 mipmapped:NO];
            desc444.storageMode=MTLStorageModeShared;
            desc444.usage=MTLTextureUsageShaderRead|MTLTextureUsageRenderTarget;
            id<MTLTexture> tgt444=[gpu newTextureWithDescriptor:desc444];
            id<MTLCommandBuffer> cmd444=[renderer.queue commandBuffer];
            assert([renderer renderDirect:p444 toTexture:tgt444 commands:cmd444]);
            [cmd444 commit];[cmd444 waitUntilCompleted];
            unsigned char px[4]={};
            [tgt444 getBytes:px bytesPerRow:4 fromRegion:MTLRegionMake2D(32,16,1,1) mipmapLevel:0];
            assert(px[0]>230&&px[1]>230&&px[2]>230&&px[3]==255);
            CVPixelBufferRelease(p444);
            assert(activeYuv444.load());
        }

        // Verify clean-rect cropping removes coded-height padding (e.g. 64x48 -> 64x32).
        CVPixelBufferRef pCrop=nullptr;
        if(CVPixelBufferCreate(kCFAllocatorDefault,64,48,kCVPixelFormatType_32BGRA,
                               (__bridge CFDictionaryRef)attrs,&pCrop)==kCVReturnSuccess&&pCrop){
            CVPixelBufferLockBaseAddress(pCrop,0);
            uint8_t *base=(uint8_t *)CVPixelBufferGetBaseAddress(pCrop);
            size_t stride=CVPixelBufferGetBytesPerRow(pCrop);
            for(size_t y=0;y<48;++y){
                uint8_t *row=base+y*stride;
                for(size_t x=0;x<64;++x){
                    // Top 32 rows pure white; bottom 16 padding rows pure red.
                    row[x*4+0]=(y<32)?255:0;
                    row[x*4+1]=(y<32)?255:0;
                    row[x*4+2]=255;
                    row[x*4+3]=255;
                }
            }
            CVPixelBufferUnlockBaseAddress(pCrop,0);
            NSDictionary *cleanDict=@{
                (__bridge NSString *)kCVImageBufferCleanApertureWidthKey:@64,
                (__bridge NSString *)kCVImageBufferCleanApertureHeightKey:@32,
                (__bridge NSString *)kCVImageBufferCleanApertureHorizontalOffsetKey:@0,
                (__bridge NSString *)kCVImageBufferCleanApertureVerticalOffsetKey:@8,
            };
            CVBufferSetAttachment(pCrop,kCVImageBufferCleanApertureKey,(__bridge CFDictionaryRef)cleanDict,kCVAttachmentMode_ShouldPropagate);
            auto descCrop=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:64 height:32 mipmapped:NO];
            descCrop.storageMode=MTLStorageModeShared;
            descCrop.usage=MTLTextureUsageShaderRead|MTLTextureUsageRenderTarget;
            id<MTLTexture> tgtCrop=[gpu newTextureWithDescriptor:descCrop];
            id<MTLCommandBuffer> cmdCrop=[renderer.queue commandBuffer];
            assert([renderer renderDirect:pCrop toTexture:tgtCrop commands:cmdCrop]);
            [cmdCrop commit];[cmdCrop waitUntilCompleted];
            unsigned char pxBottom[4]={};
            [tgtCrop getBytes:pxBottom bytesPerRow:4 fromRegion:MTLRegionMake2D(32,30,1,1) mipmapLevel:0];
            assert(pxBottom[0]>240&&pxBottom[1]>240&&pxBottom[2]>240&&pxBottom[3]==255);
            CVPixelBufferRelease(pCrop);
        }
        snap.net.rttMs=42.0;assert(overlayHealth(snap)==OverlayHealth::Warn);
        snap.net.lost=200;snap.net.delivered=1000;snap.net.rttMs=12.0;
        snap.recentLossPct=0.0;
        assert(overlayHealth(snap)==OverlayHealth::Good);
        assert([formatOverlayLines(snap) containsString:@"Perda 0.0%"]);
        snap.recentLossPct=2.5;
        assert(overlayHealth(snap)==OverlayHealth::Bad);
        snap.recentLossPct=-1.0;
        snap.net.lost=2;
        snap.gpuErrors=1;assert(overlayHealth(snap)==OverlayHealth::Bad);
        OverlayHUDView *hud=[[OverlayHUDView alloc] initWithFrame:NSMakeRect(0,0,260,100)];
        [hud applySnapshot:snap];
        assert([hud hitTest:NSMakePoint(10,10)]==nil);

        // Verify StatusBannerView is click-through and updates text cleanly.
        StatusBannerView *banner=[[StatusBannerView alloc] initWithFrame:NSMakeRect(0,0,360,90)];
        [banner setMessage:@"Sem vídeo" detail:@"Teste" isError:YES];
        assert([banner hitTest:NSMakePoint(10,10)]==nil);

        // Verify MouseToastView is click-through and handles persistent/transient release states.
        MouseToastView *toast=[[MouseToastView alloc] initWithFrame:NSMakeRect(0,0,420,34)];
        assert(toast.hidden);
        [toast showMessage:@"Mouse liberado · clique na janela" persistent:YES];
        assert(!toast.hidden && [toast.label.stringValue containsString:@"Mouse liberado"]);
        assert([toast hitTest:NSMakePoint(10,10)]==nil);
        [toast hideToast];
        assert(toast.hidden);

        // Verify click-to-recapture inside content view swallows down+up and ignores titlebar clicks.
        static bool testAssoc=true, testHidden=false;
        associateMouseFn=[](bool a){ testAssoc=a; return true; };
        cursorHideFn=[](bool h){ testHidden=h; };
        shouldHideOsCursorWhenCapturedFn=shouldHideOsCursorWhenCaptured;
        NSWindow *capWin=[[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,800,600)
            styleMask:kWindowedStyleMask backing:NSBackingStoreBuffered defer:NO];
        StreamMetalView *capView=[[StreamMetalView alloc] initWithFrame:NSMakeRect(0,0,800,600) device:gpu];
        capWin.contentView=capView;
        mouse=true; paused=true; relativeMode=false; absolute=true; hostCursorSync=true; hostCursorVisible=true;
        videoSize=CGSizeMake(1920,1080);
        // Click in titlebar (y=620 > 600) must NOT recapture.
        NSEvent *titleClick=[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:NSMakePoint(100,620)
            modifierFlags:0 timestamp:0 windowNumber:capWin.windowNumber context:nil eventNumber:1 clickCount:1 pressure:1.0];
        assert(!handleClickToRecapture(capWin, capView, titleClick));
        assert(paused && swallowMouseUpMask==0);
        // Click inside video area (x=400, y=300) recaptures immediately and swallows down+up.
        NSEvent *insideDown=[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:NSMakePoint(400,300)
            modifierFlags:0 timestamp:0 windowNumber:capWin.windowNumber context:nil eventNumber:2 clickCount:1 pressure:1.0];
        NSEvent *insideUp=[NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:NSMakePoint(400,300)
            modifierFlags:0 timestamp:0 windowNumber:capWin.windowNumber context:nil eventNumber:3 clickCount:1 pressure:0.0];
        assert(handleClickToRecapture(capWin, capView, insideDown));
        assert(!paused && hasVirtualCursor && fabs(virtualCursorPt.x-400.0)<0.5 && fabs(virtualCursorPt.y-300.0)<0.5);
        assert(consumeSwallowedMouseUp(insideUp));
        assert(!consumeSwallowedMouseUp(insideUp)); // second up not swallowed
        // Verify mouse capture disassociation & OS cursor visibility transitions on macOS.
        setMouseCapturedState(true);
        assert(!testAssoc && !testHidden); // Desktop + CUR1 active: disassociated + synced OS cursor visible
        // Verify cursor visibility helper for single-cursor guarantee (CUR1 vs baked vs relative).
        relativeMode=false; hostCursorSync=true; hostCursorVisible=true;
        assert(!shouldHideOsCursorWhenCaptured()); // synced CUR1 visible, host stripped cursor from video
        hostCursorVisible=false;
        assert(shouldHideOsCursorWhenCaptured());  // host hid cursor
        syncCapturedCursorHiddenState();
        assert(testHidden);
        hostCursorSync=false; hostCursorVisible=true;
        assert(shouldHideOsCursorWhenCaptured());  // host baked cursor in video => local OS cursor hidden
        hostCursorSync=true; relativeMode=true;
        assert(shouldHideOsCursorWhenCaptured());  // relative game mode => local OS cursor always hidden
        // Reset state cleanly and verify OS association + cursor restored.
        setMouseCapturedState(false);
        assert(testAssoc && !testHidden);
        mouse=false; paused=false; relativeMode=false; absolute=true; hostCursorSync=false; hostCursorVisible=true;
        associateMouseFn=nullptr; cursorHideFn=nullptr; shouldHideOsCursorWhenCapturedFn=nullptr;

        // Verify software AVFrame -> CVPixelBuffer conversion (YUV420P & YUV444P) + Metal direct render.
        for (AVPixelFormat fmt : {AV_PIX_FMT_YUV420P, AV_PIX_FMT_YUV444P}) {
            AVFrame *sw = av_frame_alloc();
            sw->format = fmt;
            sw->width = 64;
            sw->height = 32;
            sw->colorspace = AVCOL_SPC_BT709;
            assert(av_frame_get_buffer(sw, 32) == 0);
            for (int y = 0; y < 32; ++y) memset(sw->data[0] + y * sw->linesize[0], 235, 64);
            int ch = (fmt == AV_PIX_FMT_YUV420P) ? 16 : 32;
            int cw = (fmt == AV_PIX_FMT_YUV420P) ? 32 : 64;
            for (int y = 0; y < ch; ++y) {
                memset(sw->data[1] + y * sw->linesize[1], 128, size_t(cw));
                memset(sw->data[2] + y * sw->linesize[2], 128, size_t(cw));
            }
            CVPixelBufferRef swPix = cvPixelBufferFromAvFrame(sw);
            assert(swPix != nullptr);
            auto descSw = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:64 height:32 mipmapped:NO];
            descSw.storageMode = MTLStorageModeShared;
            descSw.usage = MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget;
            id<MTLTexture> tgtSw = [gpu newTextureWithDescriptor:descSw];
            id<MTLCommandBuffer> cmdSw = [renderer.queue commandBuffer];
            assert([renderer renderDirect:swPix toTexture:tgtSw commands:cmdSw]);
            [cmdSw commit]; [cmdSw waitUntilCompleted];
            unsigned char pxSw[4] = {};
            [tgtSw getBytes:pxSw bytesPerRow:4 fromRegion:MTLRegionMake2D(32,16,1,1) mipmapLevel:0];
            assert(pxSw[0] > 230 && pxSw[1] > 230 && pxSw[2] > 230 && pxSw[3] == 255);
            CVPixelBufferRelease(swPix);
            av_frame_free(&sw);
        }

        // Verify tri-planar 'y420' CVPixelBuffer renders directly via fragPlanar3.
        CVPixelBufferRef pY420 = nullptr;
        if (CVPixelBufferCreate(kCFAllocatorDefault, 64, 32, kCVPixelFormatType_420YpCbCr8Planar,
                                (__bridge CFDictionaryRef)attrs, &pY420) == kCVReturnSuccess && pY420) {
            CVPixelBufferLockBaseAddress(pY420, 0);
            uint8_t *yP = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pY420, 0);
            uint8_t *uP = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pY420, 1);
            uint8_t *vP = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pY420, 2);
            size_t yS = CVPixelBufferGetBytesPerRowOfPlane(pY420, 0);
            size_t uS = CVPixelBufferGetBytesPerRowOfPlane(pY420, 1);
            size_t vS = CVPixelBufferGetBytesPerRowOfPlane(pY420, 2);
            for (size_t y = 0; y < 32; ++y) memset(yP + y * yS, 235, 64);
            for (size_t y = 0; y < 16; ++y) { memset(uP + y * uS, 128, 32); memset(vP + y * vS, 128, 32); }
            CVPixelBufferUnlockBaseAddress(pY420, 0);
            auto descY420 = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:64 height:32 mipmapped:NO];
            descY420.storageMode = MTLStorageModeShared;
            descY420.usage = MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget;
            id<MTLTexture> tgtY420 = [gpu newTextureWithDescriptor:descY420];
            id<MTLCommandBuffer> cmdY420 = [renderer.queue commandBuffer];
            assert([renderer renderDirect:pY420 toTexture:tgtY420 commands:cmdY420]);
            [cmdY420 commit]; [cmdY420 waitUntilCompleted];
            unsigned char pxY[4] = {};
            [tgtY420 getBytes:pxY bytesPerRow:4 fromRegion:MTLRegionMake2D(32,16,1,1) mipmapLevel:0];
            assert(pxY[0] > 230 && pxY[1] > 230 && pxY[2] > 230 && pxY[3] == 255);
            CVPixelBufferRelease(pY420);
        }

        // Verify AppKit presentation options for borderless/Spaces fullscreen and system shortcut capture.
        assert(resolvePresentationOptions(false,true,false,false)==NSApplicationPresentationDefault);
        assert(resolvePresentationOptions(false,true,true,false)==NSApplicationPresentationDefault);
        assert(resolvePresentationOptions(true,false,true,false)==NSApplicationPresentationDefault);
        const NSApplicationPresentationOptions expectedFs=
            NSApplicationPresentationHideDock|NSApplicationPresentationHideMenuBar;
        const NSApplicationPresentationOptions fsNoCap=
            resolvePresentationOptions(true,true,false,false);
        assert(fsNoCap==expectedFs);
        assert((fsNoCap&NSApplicationPresentationAutoHideMenuBar)==0);
        assert((fsNoCap&NSApplicationPresentationFullScreen)==0);
        const NSApplicationPresentationOptions expectedCap=
            expectedFs|NSApplicationPresentationDisableProcessSwitching|
            NSApplicationPresentationDisableHideApplication|
            NSApplicationPresentationDisableAppleMenu;
        const NSApplicationPresentationOptions fsCap=
            resolvePresentationOptions(true,true,true,false);
        assert(fsCap==expectedCap);
        assert((fsCap&NSApplicationPresentationAutoHideMenuBar)==0);
        assert((fsCap&NSApplicationPresentationFullScreen)==0);
        const NSApplicationPresentationOptions spacesCap=
            resolvePresentationOptions(true,true,true,true);
        assert(spacesCap==(expectedCap|NSApplicationPresentationFullScreen));
    }
    assert(released==104);
    puts("OK Metal 3 idle resizes, direct shader, cursor gating, Annex-B parser, 104/104 buffers released, Artemis HUD");
}
