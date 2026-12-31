#define STREAM_METAL_TEST 1
#include "MetalPlayer.mm"
#include <cassert>
#include <fcntl.h>
#import <objc/runtime.h>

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
// A player window that always has the keyboard, with the mouse in the hands of the test.
static NSPoint testPointer;
static NSUInteger testPressed=0;
static bool testCovered=false, testPointerHidden=false;
static int testWarps=0;
@interface TestWindow : StreamPlayerWindow
@end
@implementation TestWindow
-(BOOL)isKeyWindow{return YES;}
-(NSPoint)mouseLocationOutsideOfEventStream{return testPointer;}
+(NSInteger)windowNumberAtPoint:(NSPoint)point belowWindowWithWindowNumber:(NSInteger)number{
    (void)point;(void)number;
    return testCovered?0:gPlayerWindow.windowNumber;
}
@end
static void testWindowedPointer(id<MTLDevice> gpu,Renderer *renderer){
    if(!canConfinePointer())return;
    [NSApplication sharedApplication];
    method_setImplementation(class_getInstanceMethod(NSApplication.class,@selector(isActive)),
        imp_implementationWithBlock(^BOOL(id){return YES;}));
    method_setImplementation(class_getClassMethod(NSEvent.class,@selector(pressedMouseButtons)),
        imp_implementationWithBlock(^NSUInteger(id){return testPressed;}));
    associateMouseFn=[](bool){return true;};
    cursorHideFn=[](bool h){testPointerHidden=h;};
    warpMouseFn=[](CGPoint){++testWarps;};
    // The packets go to the standard output.
    int channel[2];
    const int console=dup(STDOUT_FILENO);
    assert(!pipe(channel)&&dup2(channel[1],STDOUT_FILENO)!=-1&&!fcntl(channel[0],F_SETFL,O_NONBLOCK));
    struct Sent{int count=0,buttons=0;double x=-1,y=-1;bool active=false;};
    auto sent=[&]{
        Sent s;
        uint8_t p[24];
        while(read(channel[0],p,24)==24){
            if(p[4]!=10)continue;
            uint32_t x,y;
            memcpy(&x,p+6,4);memcpy(&y,p+10,4);
            s={s.count+1,p[15]|p[18],ntohl(x)/65535.0,ntohl(y)/65535.0,p[14]==1};
        }
        return s;
    };
    auto near=[](double a,double b){return fabs(a-b)<0.002;};

    TestWindow *window=[[TestWindow alloc] initWithContentRect:NSMakeRect(300,300,960,540)
        styleMask:kWindowedStyleMask backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed=NO;
    StreamMetalView *view=[[StreamMetalView alloc] initWithFrame:NSMakeRect(0,0,960,540) device:gpu];
    view.paused=YES;view.enableSetNeedsDisplay=NO;
    window.contentView=view;
    gStreamView=view;
    videoSize=CGSizeMake(1920,1080);
    setenv("STREAM_MOUSE","auto",1);setenv("STREAM_DESKTOP_INPUT","1",1);setenv("STREAM_CAPTURE_SYS_KEYS","never",1);
    installInput(window);
    hostCursorSync=true;hostCursorVisible=true;hostHoldsPointer=hasVirtualCursor=false;relativeMode=false;absolute=true;
    StoredCursorShape shape;
    shape.hash=activeHostCursorHash=9;shape.width=shape.height=32;shape.srcW=1920;shape.srcH=1080;
    shape.rgba.assign(32*32*4,255);
    gCursorShapes[9]=shape;
    NSCursor *arrow=[NSCursor arrowCursor];

    // What the clock does when the pointer is somewhere new, and the clicks that AppKit hands over.
    auto see=[&](CGFloat x,CGFloat y){
        testPointer=NSMakePoint(x,y);
        if(followNativePointer(window,view,testPointer))sendInputInternal(view,nil,nullptr,false,true);
    };
    auto click=[&](NSEventType type,CGFloat x,CGFloat y){
        testPointer=NSMakePoint(x,y);
        testPressed=type==NSEventTypeLeftMouseDown;
        [NSApp sendEvent:[NSEvent mouseEventWithType:type location:testPointer modifierFlags:0 timestamp:0
            windowNumber:window.windowNumber context:nil eventNumber:1 clickCount:1 pressure:1]];
    };
    auto heartbeat=[&]{sendInputInternal(view,nil,nullptr,true);};
    auto confined=[&]{usleep(170000);syncConfinement();return !NSIsEmptyRect(window.mouseConfinementRect);};

    // The session starts with the pointer beside the window: it stays there, free.
    testPointer=NSMakePoint(-200,270);
    syncMouseCaptureForWindow(window);
    assert(pointerIsNative()&&pointerRoams()&&!confined()&&testWarps==0);
    assert(gVisit.outside&&!testPointerHidden&&view.lastAppliedCursor==arrow);
    heartbeat();
    Sent s=sent();
    assert(s.count==1&&near(s.x,0)&&near(s.y,0.5)&&!s.buttons);
    see(-300,400);
    assert(sent().count==0);
    // In the image it is followed, with the pointer of the other computer.
    see(240,405);
    s=sent();
    assert(s.count==1&&near(s.x,0.25)&&near(s.y,0.25));
    NSCursor *host=currentSyncedCursorForView(view);
    assert(host!=arrow&&view.lastAppliedCursor==host&&fabs(host.image.size.width-28.8)<0.01);
    // It says its scale: the same drawing gets another size.
    hostTraits.known=true;hostTraits.scale=2;
    handleCursorStateChanged();
    assert(view.lastAppliedCursor!=host&&fabs(view.lastAppliedCursor.image.size.width-14.4)<0.01);
    hostTraits.scale=1;
    // Hidden there, hidden here. Outside the arrow is always visible.
    hostCursorVisible=false;
    handleCursorStateChanged();
    assert(testPointerHidden&&view.lastAppliedCursor==invisibleCursor());
    see(1200,405);
    s=sent();
    assert(s.count==1&&near(s.x,1)&&near(s.y,0.25));
    assert(!testPointerHidden&&view.lastAppliedCursor==arrow);
    handleCursorStateChanged();
    assert(!testPointerHidden&&view.lastAppliedCursor==arrow);
    see(1300,100);
    assert(sent().count==0);
    heartbeat(); // the keyboard is still there
    s=sent();
    assert(s.count==1&&near(s.x,1)&&near(s.y,0.25)&&s.active);
    see(480,270);
    assert(sent().count==1&&testPointerHidden&&view.lastAppliedCursor==invisibleCursor());
    hostCursorVisible=true;
    handleCursorStateChanged();
    assert(!testPointerHidden&&view.lastAppliedCursor==currentSyncedCursorForView(view));

    // The title bar is this Mac's: neither the click nor the drag gets there, even over the image.
    see(480,560);
    sent();
    click(NSEventTypeLeftMouseDown,480,560);
    heartbeat();
    s=sent();
    assert(s.count==1&&!s.buttons&&near(s.y,0)&&mouseCaptured);
    see(480,270);
    assert(sent().count==0&&gVisit.outside);
    click(NSEventTypeLeftMouseUp,480,270);
    assert(sent().count==0);
    see(480,270);
    assert(sent().count==1&&!gVisit.outside);
    // So is the border that resizes the window, which takes the first points of the image.
    for(NSPoint border:{NSMakePoint(1,270),NSMakePoint(959,1)}){
        see(border.x,border.y);
        sent();
        click(NSEventTypeLeftMouseDown,border.x,border.y);
        heartbeat();
        s=sent();
        assert(s.count==1&&!s.buttons);
        click(NSEventTypeLeftMouseUp,border.x,border.y);
        assert(sent().count==0);
    }
    // Not even while it is being resized, when the mouse belongs to the window.
    testPressed=1;testPointer=NSMakePoint(480,270);
    setMouseCapturedState(false);
    heartbeat();
    s=sent();
    assert(s.count==1&&!s.buttons);
    testPressed=0;
    syncMouseCaptureForWindow(window);
    // A text gesture left Control down there. It goes up before the click.
    cmdAsControl=macShortcuts=true;
    desktopKeyRaw(window,DesktopKeyKind::FlagsChanged,58,NSEventModifierFlagOption|0x20,false,true);
    for(DesktopKeyKind kind:{DesktopKeyKind::KeyDown,DesktopKeyKind::KeyUp})
        desktopKeyRaw(window,kind,123,NSEventModifierFlagOption|0x20,false,true);
    assert(macKeys.holds(0x9d));
    sent();
    // A drag from the image goes on outside, at the edge, until the button is released.
    click(NSEventTypeLeftMouseDown,900,270);
    uint8_t stroke[24];
    assert(read(channel[0],stroke,24)==24&&stroke[4]==16&&stroke[5]==0&&stroke[6]==0x9d);
    desktopKeyRaw(window,DesktopKeyKind::FlagsChanged,58,0,false,true);
    cmdAsControl=macShortcuts=false;
    s=sent();
    assert(s.count==1&&s.buttons==1&&near(s.x,900/960.0));
    see(1500,700);
    s=sent();
    assert(s.count==1&&s.buttons==1&&near(s.x,1)&&near(s.y,0)&&view.lastAppliedCursor==arrow);
    see(-50,-20);
    heartbeat();
    s=sent();
    assert(s.count==2&&s.buttons==1&&near(s.x,0)&&near(s.y,1));
    click(NSEventTypeLeftMouseUp,-50,135);
    s=sent();
    assert(s.count==1&&!s.buttons&&near(s.x,0)&&near(s.y,0.75));
    see(-60,135);
    assert(sent().count==0&&gVisit.away());
    // A release that never came is noticed by the heartbeat.
    see(480,270);
    click(NSEventTypeLeftMouseDown,480,270);
    see(-60,135);
    testPressed=0;
    heartbeat();
    s=sent();
    assert(!s.buttons&&gVisit.away());
    // Black bars, while there are any.
    videoSize=CGSizeMake(1000,1000);
    see(20,270);
    sent();
    click(NSEventTypeLeftMouseDown,20,270);
    click(NSEventTypeLeftMouseUp,20,270);
    assert(sent().count==0&&gVisit.outside&&mouseCaptured);
    videoSize=CGSizeMake(1920,1080);
    // Another window over the image.
    see(480,270);
    testCovered=true;
    usleep(40000);
    sent();
    see(500,270);
    assert(sent().count==1&&gVisit.outside);
    see(510,270);
    assert(sent().count==0);
    testCovered=false;
    usleep(40000);
    see(520,270);
    assert(sent().count==1&&!gVisit.outside);

    // Moving and resizing the window, losing and getting the keyboard: the pointer is never moved.
    see(960,135);
    sent();
    [renderer windowDidMove:[NSNotification notificationWithName:NSWindowDidMoveNotification object:window]];
    [window setContentSize:NSMakeSize(640,360)];
    heartbeat();
    s=sent();
    assert(near(s.x,1)&&near(s.y,0.75)&&fabs(virtualCursorPt.x-640)<0.01&&fabs(virtualCursorPt.y-90)<0.01);
    setMouseCapturedState(false);
    syncMouseCaptureForWindow(window);
    handleCursorStateChanged();
    heartbeat();
    s=sent();
    assert(near(s.x,1)&&near(s.y,0.75)&&testWarps==0);

    // A game took it and gives it back: once, at the place it told.
    setHostHold(true,0,0);
    followHostPointer(window);
    assert(relativeMode&&!pointerIsNative()&&!gVisit.outside&&testPointerHidden);
    testWarps=0;
    testPointer=NSMakePoint(320,180);
    setHostHold(false,0x4000,0x4000);
    followHostPointer(window);
    assert(pointerRoams()&&testWarps==1&&!testPointerHidden);
    assert(fabs(virtualCursorPt.x-160)<0.1&&fabs(virtualCursorPt.y-270)<0.1);
    testPointer=NSMakePoint(160,270);
    syncMouseCaptureForWindow(window);
    handleCursorStateChanged();
    assert(testWarps==1&&!confined());

    // Full screen keeps it in the image, and a window lets it go at once.
    gTrueFullscreen=true;
    syncMouseCaptureForWindow(window);
    assert(!pointerRoams()&&confined());
    assert(NSEqualRects(window.mouseConfinementRect,[view convertRect:videoArea(view) toView:nil]));
    testWarps=0;
    see(900,180);
    assert(testWarps==1&&!gVisit.outside);
    gTrueFullscreen=false;
    syncConfinement();
    assert(NSIsEmptyRect(window.mouseConfinementRect));
    testPointer=NSMakePoint(900,180);
    syncMouseCaptureForWindow(window);
    assert(testWarps==1&&gVisit.outside&&!confined());

    // The window takes the shape of the video, and only a window leaves its place for next time.
    NSUserDefaults *defaults=NSUserDefaults.standardUserDefaults;
    NSString *key=[@"NSWindow Frame " stringByAppendingString:kPlayerFrame];
    auto forget=[&]{[defaults removeObjectForKey:key];[defaults removeObjectForKey:@"player.fullscreen"];};
    forget();
    videoSize=CGSizeZero;
    setenv("STREAM_CLIENT_WIDTH","2880",1);setenv("STREAM_CLIENT_HEIGHT","1808",1);
    assert(CGSizeEqualToSize(expectedVideo(),CGSizeMake(2880,1808)));
    setenv("STREAM_CLIENT_WIDTH","0",1);
    assert(CGSizeEqualToSize(expectedVideo(),CGSizeMake(16,9)));
    unsetenv("STREAM_CLIENT_WIDTH");unsetenv("STREAM_CLIENT_HEIGHT");
    placeFirstTime(window);
    assert(fabs(view.frame.size.width/view.frame.size.height-16/9.0)<0.01);
    const NSRect before=window.frame;
    fitWindowToVideo(window);
    assert(NSEqualRects(window.frame,before)&&![defaults objectForKey:key]);
    videoSize=CGSizeMake(2880,1808);
    fitWindowToVideo(window);
    const NSRect fitted=window.frame;
    assert(!NSEqualRects(fitted,before)&&NSEqualSizes(window.contentAspectRatio,videoSize));
    assert(fabs(view.frame.size.width/view.frame.size.height/(2880/1808.0)-1)<0.005);
    assert(NSMinX(fitted)==NSMinX(before)&&NSMaxY(fitted)==NSMaxY(before));
    NSString *saved=[defaults stringForKey:key];
    assert(saved&&[defaults objectForKey:@"player.fullscreen"]&&![defaults boolForKey:@"player.fullscreen"]);
    gTrueFullscreen=true;
    [window setFrame:NSMakeRect(0,0,1200,900) display:NO];
    fitWindowToVideo(window);
    rememberWindow(window);
    assert(NSEqualSizes(window.frame.size,NSMakeSize(1200,900)));
    assert([[defaults stringForKey:key] isEqualToString:saved]&&[defaults boolForKey:@"player.fullscreen"]);
    gTrueFullscreen=false;
    assert([window setFrameUsingName:kPlayerFrame]&&NSEqualRects(window.frame,fitted));
    forget();

    setMouseCapturedState(false);
    syncPointerSources();
    fflush(stdout);
    dup2(console,STDOUT_FILENO);
    close(console);close(channel[0]);close(channel[1]);
    gStreamView=nil;gPlayerWindow=nil;gCursorShapes.clear();
    associateMouseFn=nullptr;cursorHideFn=nullptr;warpMouseFn=nullptr;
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
        NSCursor *synced=buildSyncedNSCursor(cm.rgba,cm.width,cm.height,cm.hotX,cm.hotY,CGSizeMake(16,16));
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
        uint8_t access[] = {'P',3,1,1,1,0};
        assert(parseSessionAccess(access,6,snap.net.access));
        NSString *text=formatOverlayLines(snap);
        assert([text containsString:@"Mic recusado"] && [text containsString:@"Webcam não · Clipboard sim"]);
        access[2]=8;
        assert(!parseSessionAccess(access,6,snap.net.access));
        assert([text containsString:@"HEVC"]&&[text containsString:@"1920×1080"]&&[text containsString:@"HDR"]);
        assert([text containsString:@"4:4:4"]&&[text containsString:@"\nPerfil  Desktop\n"]&&![text containsString:@"Modo"]);
        // The mode in use may not be the one of the profile.
        snap.mouse=snap.relative=snap.automatic=true;
        assert([formatOverlayLines(snap) containsString:@"\nModo    Jogo  ·  automático\nPerfil  Desktop\n"]);
        snap.relative=snap.automatic=false;snap.sessionMode="game";
        assert([formatOverlayLines(snap) containsString:@"\nModo    Desktop  ·  fixo\nPerfil  Jogos\n"]);
        snap.profile="Edição de vídeo";
        assert([formatOverlayLines(snap) containsString:@"\nModo    Desktop  ·  fixo\nPerfil  Edição de vídeo\n"]);
        snap.sessionMode=snap.profile=nullptr;
        assert([formatOverlayLines(snap) containsString:@"\nModo    Desktop  ·  fixo\nFPS"]);
        snap.mouse=false;
        assert(![formatOverlayLines(snap) containsString:@"Modo"]);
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
        // A program on the other computer takes the pointer and gives it back at a place.
        const uint8_t holdMsg[6]={5,1,0,0,0,0}, freeMsg[6]={5,0,0xff,0x7f,0xff,0x3f};
        ParsedCursorMsg hold;
        assert(parseCursorMessage(holdMsg,6,hold)&&hold.held);
        assert(!parseCursorMessage(holdMsg,5,hold)&&!parseCursorMessage((const uint8_t[]){5,2,0,0,0,0},6,hold));
        // What the other computer says about its screen and wheel. A longer message is a newer host.
        {
            const uint8_t told[9]={6,144,0,5,0,2,0,1,77};
            ParsedCursorMsg m{};
            assert(parseCursorMessage(told,8,m)&&m.traits.known&&m.traits.scale==1.5&&m.traits.wheelLines==5&&m.traits.wheelChars==2&&!m.traits.wheelPages&&m.traits.syncsLocks);
            assert(parseCursorMessage(told,9,m)&&!parseCursorMessage(told,7,m));
            assert(parseCursorMessage((const uint8_t[]){6,96,0,0xff,0xff,0,0,0},8,m)&&m.traits.wheelPages&&m.traits.wheelLines==3&&m.traits.wheelChars==3&&!m.traits.syncsLocks);
            assert(!parseCursorMessage((const uint8_t[]){6,0,0,3,0,3,0,1},8,m));
            static int heard=0;
            onHostTraitsChanged=[]{++heard;};
            assert(!hostTraits.known&&hostTraits.scale==1&&hostTraits.wheelLines==3);
            parseCursorMessage(told,8,m);
            setHostTraits(m.traits);
            assert(hostTraits.known&&hostTraits.scale==1.5&&heard==1);
            forgetHostCursor();
            assert(!hostTraits.known&&hostTraits.scale==1&&heard==2);
            onHostTraitsChanged=nullptr;
        }
        // How far the wheel goes: the screen there, the image here, and what the host tells of both.
        {
            auto vertical=[&]{return hostWheelRate(capView).vertical;};
            auto near=[](double a,double b){return fabs(a-b)<1e-6;};
            hostCursorSync=true;activeHostCursorHash=7;
            assert(near(vertical(),1.2*1920/800));       // no pointer yet: the size of the video
            StoredCursorShape shape{};
            shape.width=shape.height=48;shape.srcW=2560;shape.srcH=1440;
            gCursorShapes[7]=shape;
            assert(near(vertical(),1.2*2560/800/1.5));   // an older host at 150%
            hostTraits.known=true;hostTraits.scale=2;hostTraits.wheelLines=6;hostTraits.wheelChars=1;
            assert(near(vertical(),1.2*2560/800/2/2)&&near(hostWheelRate(capView).horizontal,1.2*2560/800/2*3));
            hostTraits.wheelPages=true;
            assert(near(vertical(),120/450.0));
            hostTraits={};hostCursorSync=false;
            assert(near(vertical(),3)&&near(hostWheelRate(capView).horizontal,3)); // no channel, as with a Mac
            gCursorShapes.clear();activeHostCursorHash=0;hostCursorSync=true;
            assert(playsGame()); // the relative mode from above
            relativeMode=false;assert(!playsGame());
            hostHoldsPointer=true;assert(playsGame());
            hostHoldsPointer=false;relativeMode=true;
        }
        assert(parseCursorMessage(freeMsg,6,hold)&&!hold.held&&hold.x==32767&&hold.y==16383);
        gStreamView=capView;autoMouse=true;gameSession=true;
        hostCursorSync=false;assert(autoWantsRelative());  // no channel: the game session decides
        hostCursorSync=true;assert(autoWantsRelative());   // so it does with a host that never tells
        gameSession=false;assert(!autoWantsRelative());gameSession=true;
        hostTraits.known=true;assert(!autoWantsRelative());
        setHostHold(true,0,0);assert(autoWantsRelative());
        relativeMode=true;
        setHostHold(hold.held,hold.x,hold.y);
        const CGRect shown=videoArea(capView);
        assert(!autoWantsRelative());
        assert(fabs(virtualCursorPt.x-CGRectGetMidX(shown))<.1);
        assert(fabs(virtualCursorPt.y-(CGRectGetMaxY(shown)-shown.size.height/4))<.1);
        // A new window size lets the pointer go until the system knows the size.
        if(canConfinePointer()){
            canConfinePointerFn=canConfinePointer;gPlayerWindow=capWin;relativeMode=false;gTrueFullscreen=true;
            for(CGFloat width:{900.0,700.0}){
                [capWin setContentSize:NSMakeSize(width,600)];
                mouseCaptured=true; // the window is not key here, and the new size released it
                syncConfinement();
                assert(NSIsEmptyRect(capWin.mouseConfinementRect));
                usleep(170000);
                syncConfinement();
                assert(NSEqualRects(capWin.mouseConfinementRect,[capView convertRect:videoArea(capView) toView:nil]));
            }
            mouseCaptured=false;
            syncConfinement();
            assert(NSIsEmptyRect(capWin.mouseConfinementRect));
            canConfinePointerFn=nullptr;gPlayerWindow=nil;gTrueFullscreen=false;
        }
        gStreamView=nil;autoMouse=gameSession=false;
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

        // Only the bytes from 16 to 20 are notices. The others are states of the session or unknown.
        for (int code = 0; code < 256; ++code)
            assert((quickNotice(uint8_t(code)) != nil) == (code >= 16 && code <= 20));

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

        // The keyboard settings reach the player, and Caps Lock follows the focus and the other computer.
        for(const char *name:{"STREAM_DESKTOP_INPUT","STREAM_CMD_AS_CTRL","STREAM_MAC_SHORTCUTS"})setenv(name,"1",1);
        relativeMode=paused=hostHoldsPointer=false;
        installInput(capWin);
        assert(macShortcutsApply()&&!keyboardFocusedFn());
        hostHoldsPointer=true;assert(!macShortcutsApply());hostHoldsPointer=false;
        static int capsAsked=0;
        capsLockFn=[]{++capsAsked;return true;};keyboardFocusedFn=[]{return true;};emitInput=false;
        HostTraits locks;locks.known=locks.syncsLocks=true;
        setHostTraits(locks);assert(capsAsked==1);
        [renderer windowDidBecomeKey:[NSNotification notificationWithName:NSWindowDidBecomeKeyNotification object:capWin]];
        assert(capsAsked==2);
        [NSNotificationCenter.defaultCenter postNotificationName:NSApplicationDidBecomeActiveNotification object:nil];
        assert(capsAsked==3);
        setHostTraits({});assert(capsAsked==3);
        emitInput=true;
        testWindowedPointer(gpu,renderer);
    }
    assert(released==104);
    puts("OK Metal 3 idle resizes, direct shader, cursor gating, Annex-B parser, 104/104 buffers released, Artemis HUD");
}
