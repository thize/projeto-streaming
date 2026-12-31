#import <MetalKit/MetalKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include "VideoLayout.h"
// Native low-latency player. RAW1/RFD1 uses direct VideoToolbox + Metal YUV shader;
// legacy MPEG-TS/MKV keeps the libavformat path untouched.
#import <Cocoa/Cocoa.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CVMetalTextureCache.h>
#import <GameController/GameController.h>
#import <VideoToolbox/VideoToolbox.h>
#include <arpa/inet.h>
#include <atomic>
#include <condition_variable>
#include <cstdlib>
#include <dlfcn.h>
#include <mutex>
#include <pthread/qos.h>
#include <signal.h>
#include <sys/stat.h>
#include <thread>
#include <unistd.h>
#include <unordered_map>
#include <vector>
#import <CoreImage/CoreImage.h>
#import <QuartzCore/CAMetalLayer.h>
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/hwcontext.h>
#include <libavutil/opt.h>
}

static uint32_t seqNo, posX, posY;
static uint8_t keys;
static CGSize videoSize;
static std::atomic<int> gVideoW{0}, gVideoH{0};
static void sendInput(MTKView *view, NSEvent *event = nullptr, bool heartbeat = false);
static bool emitInput, mouse, pad, absolute, mic, muted, initialRelative, rawMouse;
static bool enabledFlag(const char *name) {
    const char *v = getenv(name);
    return v && !strcmp(v, "1");
}
#include "DesktopInput.h"
static std::atomic<int64_t> lastIdrReqMs{0};
static void requestIdrFromHost() {
    // Someone who only watches needs it too. Outside the client, stdout may be a terminal.
    static const bool piped = [] {
        struct stat s;
        return !fstat(STDOUT_FILENO, &s) && (S_ISFIFO(s.st_mode) || S_ISSOCK(s.st_mode));
    }();
    if (!emitInput && !piped) return;
    const int64_t nowMs = int64_t(CACurrentMediaTime() * 1000.0);
    int64_t prev = lastIdrReqMs.load(std::memory_order_relaxed);
    if (nowMs - prev < 500) return;
    if (!lastIdrReqMs.compare_exchange_strong(prev, nowMs)) return;
    uint8_t p[24] = {};
    p[4] = 22;
    send(p);
}

static NSCursor *invisibleCursor() {
    static NSCursor *cursor = nil;
    if (!cursor) {
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
            initWithBitmapDataPlanes:NULL pixelsWide:1 pixelsHigh:1
            bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
            colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:4 bitsPerPixel:32];
        memset(rep.bitmapData, 0, 4);
        NSImage *img = [[NSImage alloc] initWithSize:NSMakeSize(1, 1)];
        [img addRepresentation:rep];
        cursor = [[NSCursor alloc] initWithImage:img hotSpot:NSZeroPoint];
    }
    return cursor;
}

// Share of the view height behind the camera housing. Written on the main thread, also read by the
// render thread. Drawing, cursor and mouse must all use it, or clicks land beside the image.
static std::atomic<float> gTopInset{0};
static CGRect usableBounds(NSView *view) {
    return clearOfNotch(view.bounds, videoSize,
        gTopInset.load(std::memory_order_relaxed) * view.bounds.size.height, !view.isFlipped);
}
static CGRect videoArea(NSView *view) {
    return videoRect(usableBounds(view), videoSize);
}

enum class CursorDisplayMode { SystemArrow, Invisible, SyncedHost };

static CursorDisplayMode resolveClientCursorMode(CGRect bounds, CGSize vidSize, CGPoint pt,
                                                 bool mouseOn, bool isPaused, bool isKey,
                                                 bool isActive, bool isGrabbed,
                                                 bool syncActive, bool syncVisible) {
    if (!mouseOn || isPaused || !isKey || !isActive) return CursorDisplayMode::SystemArrow;
    if (isGrabbed) return CursorDisplayMode::Invisible;
    CGRect imgRect = videoRect(bounds, vidSize);
    if (CGRectIsEmpty(imgRect) || !CGRectContainsPoint(imgRect, pt)) {
        return CursorDisplayMode::SystemArrow;
    }
    if (!syncActive || !syncVisible) return CursorDisplayMode::Invisible;
    return CursorDisplayMode::SyncedHost;
}

static bool shouldHideClientCursor(CGRect bounds, CGSize vidSize, CGPoint pt,
                                   bool mouseOn, bool isPaused, bool isKey,
                                   bool isActive, bool isGrabbed) {
    return resolveClientCursorMode(bounds, vidSize, pt, mouseOn, isPaused, isKey,
                                   isActive, isGrabbed, false, false) == CursorDisplayMode::Invisible;
}

struct ParsedCursorMsg {
    uint8_t tag = 0;
    uint64_t hash = 0;
    uint16_t width = 0;
    uint16_t height = 0;
    uint16_t hotX = 0;
    uint16_t hotY = 0;
    uint16_t srcW = 0;
    uint16_t srcH = 0;
    const uint8_t *rgba = nullptr;
    size_t rgbaLen = 0;
    // Tag 5: a program there took the pointer, or gave it back at this place (0 to 65535).
    bool held = false;
    uint16_t x = 0;
    uint16_t y = 0;
    // Tag 6: its screen and its wheel.
    HostTraits traits;
};

static inline uint16_t readU16Le(const uint8_t *p) {
    return uint16_t(p[0]) | (uint16_t(p[1]) << 8);
}

static inline uint64_t readU64Le(const uint8_t *p) {
    uint64_t v = 0;
    for (int i = 0; i < 8; ++i) v |= uint64_t(p[i]) << (i * 8);
    return v;
}

static bool parseCursorMessage(const uint8_t *buf, size_t len, ParsedCursorMsg &out) {
    out = {};
    if (!buf || len < 1) return false;
    out.tag = buf[0];
    if (out.tag == 1 || out.tag == 2) {
        return len == 1;
    }
    if (out.tag == 3) {
        if (len != 9) return false;
        out.hash = readU64Le(buf + 1);
        return true;
    }
    if (out.tag == 5) {
        if (len != 6 || buf[1] > 1) return false;
        out.held = buf[1] == 1;
        out.x = readU16Le(buf + 2);
        out.y = readU16Le(buf + 4);
        return true;
    }
    if (out.tag == 6) {
        // A newer host may say more after these fields.
        if (len < 8) return false;
        const uint16_t dpi = readU16Le(buf + 1), lines = readU16Le(buf + 3), chars = readU16Le(buf + 5);
        if (dpi < 48 || dpi > 960) return false;
        out.traits.known = true;
        out.traits.scale = dpi / 96.0;
        out.traits.wheelPages = lines == 0xffff;
        // Zero turns the wheel off there, whatever it is sent.
        if (lines && !out.traits.wheelPages) out.traits.wheelLines = lines;
        if (chars) out.traits.wheelChars = chars;
        out.traits.syncsLocks = buf[7] & 1;
        return true;
    }
    if (out.tag == 4) {
        if (len < 21) return false;
        out.hash = readU64Le(buf + 1);
        out.width = readU16Le(buf + 9);
        out.height = readU16Le(buf + 11);
        out.hotX = readU16Le(buf + 13);
        out.hotY = readU16Le(buf + 15);
        out.srcW = readU16Le(buf + 17);
        out.srcH = readU16Le(buf + 19);
        if (out.width == 0 || out.width > 256 || out.height == 0 || out.height > 256) return false;
        if (out.hotX >= out.width || out.hotY >= out.height) return false;
        const size_t expected = size_t(out.width) * size_t(out.height) * 4;
        if (len != 21 + expected) return false;
        out.rgba = buf + 21;
        out.rgbaLen = expected;
        return true;
    }
    return false;
}

static NSCursor *buildSyncedNSCursor(const uint8_t *rgba, uint16_t w, uint16_t h,
                                     uint16_t hotX, uint16_t hotY, CGSize size) {
    if (!rgba || w == 0 || h == 0 || w > 256 || h > 256 || hotX >= w || hotY >= h) return nil;
    double hsX = (double(hotX) / double(w)) * size.width;
    double hsY = (double(hotY) / double(h)) * size.height;
    hsX = fmin(fmax(0.0, hsX), fmax(0.0, size.width - 1.0));
    hsY = fmin(fmax(0.0, hsY), fmax(0.0, size.height - 1.0));
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
        initWithBitmapDataPlanes:NULL pixelsWide:w pixelsHigh:h
        bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
        colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:w * 4 bitsPerPixel:32];
    if (!rep || !rep.bitmapData) return nil;
    uint8_t *dst = rep.bitmapData;
    const size_t pixels = size_t(w) * size_t(h);
    for (size_t i = 0; i < pixels; ++i) {
        const uint8_t r = rgba[i * 4 + 0];
        const uint8_t g = rgba[i * 4 + 1];
        const uint8_t b = rgba[i * 4 + 2];
        const uint8_t a = rgba[i * 4 + 3];
        dst[i * 4 + 0] = uint8_t((uint16_t(r) * a + 127) / 255);
        dst[i * 4 + 1] = uint8_t((uint16_t(g) * a + 127) / 255);
        dst[i * 4 + 2] = uint8_t((uint16_t(b) * a + 127) / 255);
        dst[i * 4 + 3] = a;
    }
    NSImage *img = [[NSImage alloc] initWithSize:size];
    [img addRepresentation:rep];
    return [[NSCursor alloc] initWithImage:img hotSpot:NSMakePoint(hsX, hsY)];
}

struct StoredCursorShape {
    uint64_t hash = 0;
    uint16_t width = 0;
    uint16_t height = 0;
    uint16_t hotX = 0;
    uint16_t hotY = 0;
    uint16_t srcW = 0;
    uint16_t srcH = 0;
    std::vector<uint8_t> rgba;
};

static bool hostCursorSync = false;
static bool hostCursorVisible = true;
static bool hostHoldsPointer = false;
static bool gameSession = false;
static uint64_t activeHostCursorHash = 0;
static std::unordered_map<uint64_t, StoredCursorShape> gCursorShapes;
static std::vector<uint64_t> gCursorShapeOrder;
static NSMutableDictionary<NSString *, NSCursor *> *gSyncedCursorCache = nil;

// An older host does not tell its scale, but its pointer does.
static double hostScale(const StoredCursorShape &shape) {
    return hostTraits.known ? hostTraits.scale : scaleFromPointer(shape.width, shape.height);
}
static NSCursor *currentSyncedCursorForView(NSView *view) {
    auto it = gCursorShapes.find(activeHostCursorHash);
    if (it == gCursorShapes.end()) return [NSCursor arrowCursor];
    const StoredCursorShape &shape = it->second;
    CGSize videoScale = CGSizeMake(1, 1);
    CGRect imgRect = videoArea(view);
    if (shape.srcW > 0 && shape.srcH > 0 && !CGRectIsEmpty(imgRect)) {
        videoScale = CGSizeMake(imgRect.size.width / shape.srcW, imgRect.size.height / shape.srcH);
    }
    const CGSize size = hostPointerSize(CGSizeMake(shape.width, shape.height), hostScale(shape), videoScale);
    if (!gSyncedCursorCache) gSyncedCursorCache = [NSMutableDictionary dictionary];
    NSString *key = [NSString stringWithFormat:@"%llx:%lld:%lld",
        (unsigned long long)shape.hash, llround(size.width * 2.0), llround(size.height * 2.0)];
    NSCursor *cached = gSyncedCursorCache[key];
    if (cached) return cached;
    NSCursor *built = buildSyncedNSCursor(shape.rgba.data(), shape.width, shape.height,
                                          shape.hotX, shape.hotY, size);
    if (!built) return [NSCursor arrowCursor];
    if (gSyncedCursorCache.count >= 64) [gSyncedCursorCache removeAllObjects];
    gSyncedCursorCache[key] = built;
    return built;
}

static NSCursor *currentSyncedCursorForView(NSView *view);
static void showMouseToast(NSString *text, bool persistent);
static void syncMouseCaptureForWindow(NSWindow *window);
static bool isPlayerFullscreen(NSWindow *window);
static bool pointerRoams();

// In a window the pointer comes and goes. Outside the image it belongs to this Mac, except for a drag
// that began in the image. One that began outside does not come in.
struct PointerVisit {
    bool outside = false;
    unsigned held = 0; // buttons pressed in the image
    bool away() const { return outside && !held; }
    // True while there is a place to tell: in the image, in a drag from it, or just gone.
    bool move(bool inImage, bool pressed) {
        const bool was = away();
        outside = !inImage || (was && pressed);
        return !was || !away();
    }
    bool press(unsigned button, bool inImage) {
        if (!inImage && !held) return false;
        held |= button;
        return true;
    }
};
static PointerVisit gVisit;

static bool shouldHideOsCursorWhenCaptured() {
    return relativeMode || (!gVisit.outside && (!hostCursorSync || !hostCursorVisible));
}

static bool shouldCaptureMouseForWindow(NSWindow *window) {
    return mouse && window && NSApp.active && window.isKeyWindow &&
           !paused && !inLiveResize && !pendingNonClientActivate && !window.isMiniaturized;
}

// Missing from the public headers. SDL confines the pointer with it since macOS 13.2.
@interface NSWindow (StreamPointer)
@property NSRect mouseConfinementRect;
@end
static bool canConfinePointer() {
    static const bool can = [NSWindow instancesRespondToSelector:@selector(setMouseConfinementRect:)];
    return can;
}

// A host that tells its traits also tells when a program takes the pointer. Without that there is no
// telling what a game does with it.
static bool autoWantsRelative() {
    return hostCursorSync && hostTraits.known ? hostHoldsPointer : gameSession;
}

static void warpCursorToViewPoint(NSWindow *window, NSView *view, CGPoint viewPt) {
    if (!window || !view) return;
    NSPoint winPt = [view convertPoint:NSMakePoint(viewPt.x, viewPt.y) toView:nil];
    NSPoint screenPt = [window convertPointToScreen:winPt];
    const CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
    if (primaryH <= 0.0) return;
    warpOsCursorToCGPoint(appKitScreenPointToCG(screenPt, primaryH));
}

static CFTimeInterval gLastCursorWarpAt = 0;
static BOOL gCursorWarpScheduled = NO;
static bool gHasPendingCursorWarp = false;
static CGPoint gPendingCursorWarpPt = CGPointZero;
static void warpCursorCoalesced(NSWindow *window, NSView *view, CGPoint viewPt) {
    const CFTimeInterval now = CACurrentMediaTime();
    if (now - gLastCursorWarpAt >= 0.004) {
        gHasPendingCursorWarp = false;
        gLastCursorWarpAt = now;
        warpCursorToViewPoint(window, view, viewPt);
        return;
    }
    gPendingCursorWarpPt = viewPt;
    gHasPendingCursorWarp = true;
    if (gCursorWarpScheduled) return;
    gCursorWarpScheduled = YES;
    __weak NSWindow *weakWin = window;
    __weak NSView *weakView = view;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 4 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        gCursorWarpScheduled = NO;
        if (!gHasPendingCursorWarp) return;
        gHasPendingCursorWarp = false;
        NSWindow *w = weakWin;
        NSView *v = weakView;
        if (!w || !v || !mouseCaptured || relativeMode || !hostCursorSync || !hostCursorVisible) return;
        gLastCursorWarpAt = CACurrentMediaTime();
        warpCursorToViewPoint(w, v, gPendingCursorWarpPt);
    });
}

static bool handleClickToRecapture(NSWindow *window, NSView *view, NSEvent *e) {
    if (!mouse || !paused || !window || !view || !e) return false;
    NSPoint pt = [view convertPoint:e.locationInWindow fromView:nil];
    if (!NSPointInRect(pt, view.bounds)) return false;
    CGRect bounds = clampBoundsOrFallback(view.bounds, videoArea(view));
    virtualCursorPt = clampPointToRect(CGPointMake(pt.x, pt.y), bounds);
    hasVirtualCursor = true;
    swallowMouseUpMask |= (1u << (unsigned(e.buttonNumber) & 31u));
    setPausedState(window, false, true);
    return true;
}

static unsigned buttonBit(NSEvent *e) {
    return e.buttonNumber >= 0 && e.buttonNumber < 5 ? 1u << unsigned(e.buttonNumber) : 0;
}

static bool consumeSwallowedMouseUp(NSEvent *e) {
    if (!e || swallowMouseUpMask == 0) return false;
    const unsigned bit = 1u << (unsigned(e.buttonNumber) & 31u);
    if ((swallowMouseUpMask & bit) == 0) return false;
    swallowMouseUpMask &= ~bit;
    return true;
}

@interface StreamMetalView : MTKView
@property(strong) NSTrackingArea *cursorArea;
@property(strong) NSCursor *lastAppliedCursor;
-(NSCursor *)capturedCursor;
-(NSCursor *)desiredCursorForPoint:(NSPoint)pt;
-(void)refreshCursor;
-(void)enforceCursorForPoint:(NSPoint)pt force:(BOOL)force;
@end

@implementation StreamMetalView
-(void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.cursorArea) [self removeTrackingArea:self.cursorArea];
    NSTrackingAreaOptions opts = NSTrackingMouseEnteredAndExited |
        NSTrackingMouseMoved | NSTrackingCursorUpdate |
        NSTrackingActiveInKeyWindow | NSTrackingInVisibleRect;
    self.cursorArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:opts owner:self userInfo:nil];
    [self addTrackingArea:self.cursorArea];
}
-(void)setFrameSize:(NSSize)newSize {
    [super setFrameSize:newSize];
    if (mouseCaptured && self.window) {
        syncMouseCaptureForWindow(self.window);
    } else {
        [self refreshCursor];
    }
}
-(NSCursor *)capturedCursor {
    if (relativeMode || !hostCursorSync || !hostCursorVisible) return invisibleCursor();
    return currentSyncedCursorForView(self);
}
-(NSCursor *)desiredCursorForPoint:(NSPoint)pt {
    if (mouseCaptured) return gVisit.outside ? [NSCursor arrowCursor] : [self capturedCursor];
    CursorDisplayMode mode = resolveClientCursorMode(
        usableBounds(self), videoSize, pt, mouse, paused,
        self.window.isKeyWindow, NSApp.active, grabbed,
        hostCursorSync, hostCursorVisible);
    if (mode == CursorDisplayMode::Invisible) return invisibleCursor();
    if (mode == CursorDisplayMode::SyncedHost) return currentSyncedCursorForView(self);
    return [NSCursor arrowCursor];
}
-(void)resetCursorRects {
    [self discardCursorRects];
    if (mouse && !paused && self.window.isKeyWindow && NSApp.active) {
        NSRect area = (mouseCaptured || grabbed) && !pointerRoams()
            ? self.bounds
            : NSIntersectionRect(self.bounds, videoArea(self));
        if (!NSIsEmptyRect(area)) {
            NSCursor *cur = mouseCaptured ? [self capturedCursor]
                : [self desiredCursorForPoint:NSMakePoint(NSMidX(area), NSMidY(area))];
            [self addCursorRect:area cursor:cur];
        }
    }
}
-(void)enforceCursorForPoint:(NSPoint)pt force:(BOOL)force {
    NSCursor *desired = [self desiredCursorForPoint:pt];
    if (cursorHidden && desired == [NSCursor arrowCursor]) return;
    // Out there the arrow is set once: the border of the window has pointers of its own.
    if (gVisit.outside && self.lastAppliedCursor == desired) return;
    if (!force && self.lastAppliedCursor == desired) return;
    self.lastAppliedCursor = desired;
    [desired set];
}
-(void)cursorUpdate:(NSEvent *)event {
    NSPoint pt = (mouseCaptured && hasVirtualCursor)
        ? NSMakePoint(virtualCursorPt.x, virtualCursorPt.y)
        : [self convertPoint:event.locationInWindow fromView:nil];
    [self enforceCursorForPoint:pt force:YES];
}
-(void)mouseMoved:(NSEvent *)event {
    NSPoint pt = (mouseCaptured && hasVirtualCursor)
        ? NSMakePoint(virtualCursorPt.x, virtualCursorPt.y)
        : [self convertPoint:event.locationInWindow fromView:nil];
    [self enforceCursorForPoint:pt force:NO];
}
-(void)mouseEntered:(NSEvent *)event {
    [self cursorUpdate:event];
}
-(void)mouseExited:(NSEvent *)event {
    if (!mouseCaptured && !grabbed && !cursorHidden) {
        NSCursor *arrow = [NSCursor arrowCursor];
        self.lastAppliedCursor = arrow;
        [arrow set];
    }
}
-(void)refreshCursor {
    if (!self.window) return;
    [self.window invalidateCursorRectsForView:self];
    NSPoint pt = (mouseCaptured && hasVirtualCursor)
        ? NSMakePoint(virtualCursorPt.x, virtualCursorPt.y)
        : [self convertPoint:self.window.mouseLocationOutsideOfEventStream fromView:nil];
    [self enforceCursorForPoint:pt force:YES];
}
@end

static __weak StreamMetalView *gStreamView = nil;
static __weak NSWindow *gPlayerWindow = nil;

// False from the moment the pointer comes back to the system until it is put in its place.
static bool nativePointerPlaced = false;

// Only full screen keeps the system pointer in the image. In a window it is free to leave.
static bool windowFreesPointer() {
    return !relativeMode && canConfinePointerFn && canConfinePointerFn() && !isPlayerFullscreen(gPlayerWindow);
}
static bool pointerRoams() { return mouseCaptured && windowFreesPointer(); }

// The last place of the pointer in the image, from 0 to 1 and from the top left, as the packets have
// it. It is still right after the window changes size.
static CGPoint gPlace = CGPointMake(0.5, 0.5);
static CGPoint imagePoint(NSView *view, CGPoint place) {
    const CGRect image = clampBoundsOrFallback(view.bounds, videoArea(view));
    return CGPointMake(CGRectGetMinX(image) + place.x * image.size.width,
        CGRectGetMinY(image) + (view.isFlipped ? place.y : 1.0 - place.y) * image.size.height);
}
static void keepPlace(NSView *view, CGPoint pt) {
    const CGRect image = clampBoundsOrFallback(view.bounds, videoArea(view));
    virtualCursorPt = pt;
    hasVirtualCursor = true;
    const double up = (pt.y - CGRectGetMinY(image)) / image.size.height;
    gPlace = CGPointMake((pt.x - CGRectGetMinX(image)) / image.size.width, view.isFlipped ? up : 1.0 - up);
}
static bool inImage(NSView *view, NSPoint windowPt) {
    return NSMouseInRect([view convertPoint:windowPt fromView:nil],
        clampBoundsOrFallback(view.bounds, videoArea(view)), view.isFlipped);
}
// The first points of the image also resize the window. A click there is for this Mac.
static bool clickInImage(NSView *view, NSPoint windowPt) {
    return inImage(view, windowPt) && [view.superview hitTest:windowPt] == view;
}
static bool inFront(NSWindow *window, NSPoint windowPt) {
    return [window.class windowNumberAtPoint:[window convertPointToScreen:windowPt]
                 belowWindowWithWindowNumber:0] == window.windowNumber;
}
// Another window can be over the image. Asking takes some 45 us, so the answer lasts a little, and a
// pointer that stops meanwhile is looked at once more.
static CFTimeInterval gCoverAskedAt = 0;
static bool gCoverGuessed = false;
static bool pointerOnImage(NSWindow *window, NSView *view, NSPoint windowPt) {
    static bool covered = false;
    gCoverGuessed = false;
    if (!inImage(view, windowPt)) { gCoverAskedAt = 0; return false; }
    const CFTimeInterval now = CACurrentMediaTime();
    if (now - gCoverAskedAt > 0.03) {
        gCoverAskedAt = now;
        covered = !inFront(window, windowPt);
    } else gCoverGuessed = true;
    return !covered;
}

static void syncMouseCaptureForWindow(NSWindow *window) {
    NSWindow *w = window ?: gPlayerWindow;
    if (!shouldCaptureMouseForWindow(w)) {
        setMouseCapturedState(false);
        return;
    }
    StreamMetalView *view = gStreamView;
    if (!view && [w.contentView isKindOfClass:StreamMetalView.class]) {
        view = (StreamMetalView *)w.contentView;
    }
    if (!view || CGRectIsEmpty(view.bounds)) return;
    CGRect bounds = clampBoundsOrFallback(view.bounds, videoArea(view));
    CGPoint centerPt = CGPointMake(CGRectGetMidX(bounds), CGRectGetMidY(bounds));
    const bool wasCaptured = mouseCaptured, wasNative = pointerIsNative();
    const NSPoint at = w.mouseLocationOutsideOfEventStream, cur = [view convertPoint:at fromView:nil];
    const bool returning = wasCaptured && hasVirtualCursor && !(wasNative && nativePointerPlaced);
    const bool roams = windowFreesPointer();
    if (returning) {
        virtualCursorPt = clampPointToRect(virtualCursorPt, bounds);
        gVisit.outside = false;
    } else if (roams) {
        const bool here = pointerOnImage(w, view, at);
        const unsigned pressed = unsigned(NSEvent.pressedMouseButtons) & 31;
        if (!wasCaptured) gVisit.held = here ? pressed & ~swallowMouseUpMask : 0;
        gVisit.move(here, pressed);
        keepPlace(view, gVisit.away() && hasVirtualCursor ? imagePoint(view, gPlace)
                                                          : clampPointToRect(CGPointMake(cur.x, cur.y), bounds));
    } else {
        virtualCursorPt = NSPointInRect(cur, view.bounds)
            ? clampPointToRect(CGPointMake(cur.x, cur.y), bounds)
            : centerPt;
        hasVirtualCursor = true;
        gVisit.outside = false;
    }
    setMouseCapturedState(true);
    if (roams && !returning) {
        nativePointerPlaced = true; // it is where the person left it
    } else if (pointerIsNative()) {
        if (hypot(virtualCursorPt.x - cur.x, virtualCursorPt.y - cur.y) > 1.0) {
            warpCursorToViewPoint(w, view, virtualCursorPt);
            // Right after a warp the system holds the mouse back, unless it is associated again.
            setMouseAssociated(true);
        }
        nativePointerPlaced = true;
    } else if (mouseCaptured) {
        CGPoint warpTarget = (relativeMode || !hostCursorSync || !hostCursorVisible) ? centerPt : virtualCursorPt;
        warpCursorToViewPoint(w, view, warpTarget);
    }
}

// Keeps the system pointer inside the image in full screen, or lets it go. An area given together with
// a new window size is worked out by the system with the old size, and changing between full screen
// and window would leave part of the image out of reach. It takes the right one some 50 ms later.
static void syncConfinement() {
    static NSSize sized = NSZeroSize;
    static CFTimeInterval readyAt = 0;
    NSWindow *w = gPlayerWindow;
    StreamMetalView *v = gStreamView;
    if (!w || !canConfinePointer()) return;
    const CFTimeInterval now = CACurrentMediaTime();
    if (!NSEqualSizes(w.frame.size, sized)) {
        sized = w.frame.size;
        readyAt = now + 0.15;
    }
    const NSRect rect = v && pointerIsNative() && !pointerRoams() && now >= readyAt
        ? [v convertRect:clampBoundsOrFallback(v.bounds, videoArea(v)) toView:nil]
        : NSZeroRect;
    if (!NSEqualRects(w.mouseConfinementRect, rect)) w.mouseConfinementRect = rect;
}

static void syncPointerSources();
static void syncScrollTap(bool closing = false);
static void handleCursorStateChanged() {
    StreamMetalView *v = gStreamView;
    const bool native = v && pointerIsNative();
    if (!native) gVisit.outside = false;
    if (!mouseCaptured) gVisit.held = 0;
    syncCapturedCursorHiddenState();
    syncConfinement();
    if (!native) nativePointerPlaced = false;
    if (!native && mouseCaptured && v && gPlayerWindow && !relativeMode && hostCursorSync && hostCursorVisible && hasVirtualCursor) {
        CGRect bounds = clampBoundsOrFallback(v.bounds, videoArea(v));
        virtualCursorPt = clampPointToRect(virtualCursorPt, bounds);
        warpCursorToViewPoint(gPlayerWindow, v, virtualCursorPt);
    }
    syncPointerSources();
    syncScrollTap();
    if (v) [v refreshCursor];
}

// moveOnly repeats the buttons of the last packet. The state of the hardware can be ahead of the
// clicks still in the queue, and reading it here would play them twice.
static void sendInputInternal(MTKView *view, NSEvent *event, const NSPoint *explicitWinPt, bool heartbeat,
                              bool moveOnly = false);
static CFTimeInterval lastMouseSent = 0;
static BOOL mouseTrailingScheduled = NO;
static bool hasPendingMousePt = false;
static NSPoint pendingMouseWinPt = NSZeroPoint;
static void sendInputCoalesced(MTKView *view, NSEvent *event) {
    CFTimeInterval now = CACurrentMediaTime();
    if (now - lastMouseSent >= 0.002) {
        hasPendingMousePt = false;
        lastMouseSent = now;
        sendInputInternal(view, event, nullptr, false, !event);
        return;
    }
    pendingMouseWinPt = event ? event.locationInWindow : view.window.mouseLocationOutsideOfEventStream;
    hasPendingMousePt = true;
    if (mouseTrailingScheduled) return;
    mouseTrailingScheduled = YES;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        mouseTrailingScheduled = NO;
        if (!hasPendingMousePt) return;
        NSPoint pt = pendingMouseWinPt;
        hasPendingMousePt = false;
        lastMouseSent = CACurrentMediaTime();
        sendInputInternal(view, nil, &pt, false, true);
    });
}

// The system moved the pointer: read where it is instead of adding up its movement. False when the
// other computer has nothing to hear.
static bool followNativePointer(NSWindow *window, StreamMetalView *view, NSPoint windowPt) {
    const NSPoint pt = [view convertPoint:windowPt fromView:nil];
    const CGRect bounds = clampBoundsOrFallback(view.bounds, videoArea(view));
    const CGPoint inside = CGPointMake(fmin(CGRectGetMaxX(bounds), fmax(CGRectGetMinX(bounds), pt.x)),
                                       fmin(CGRectGetMaxY(bounds), fmax(CGRectGetMinY(bounds), pt.y)));
    if (pointerRoams()) {
        const bool wasOutside = gVisit.outside;
        const bool told = gVisit.move(pointerOnImage(window, view, windowPt), NSEvent.pressedMouseButtons != 0);
        if (told) keepPlace(view, inside);
        if (gVisit.outside != wasOutside) {
            syncCapturedCursorHiddenState();
            [view refreshCursor];
        }
        return told;
    }
    keepPlace(view, inside);
    // The confinement does not reach a pointer moved by another program.
    if (hypot(inside.x - pt.x, inside.y - pt.y) <= 1.0) return true;
    virtualCursorPt = clampPointToRect(inside, bounds);
    warpCursorToViewPoint(window, view, virtualCursorPt);
    setMouseAssociated(true);
    return true;
}

// AppKit hands over the movement of the mouse once per refresh of the screen, up to 16 ms late.
// The place of the pointer is always current, and reading it takes less than a microsecond.
static CGPoint gPointerSeen = CGPointZero;
static void forgetSeenPointer() { gPointerSeen = CGPointMake(INFINITY, INFINITY); }
static void readNativePointer() {
    StreamMetalView *v = gStreamView;
    NSWindow *w = gPlayerWindow;
    if (!v || !w || !pointerIsNative()) return;
    syncConfinement();
    if (localUiOwnsInput(NSRunLoop.currentRunLoop.currentMode)) return;
    CGEventRef now = CGEventCreate(nullptr);
    if (!now) return;
    const CGPoint at = CGEventGetLocation(now);
    CFRelease(now);
    const bool guessed = gCoverGuessed && CACurrentMediaTime() - gCoverAskedAt > 0.03;
    if (CGPointEqualToPoint(at, gPointerSeen) && !guessed) return;
    gPointerSeen = at;
    const CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
    if (followNativePointer(w, v, [w convertPointFromScreen:NSMakePoint(at.x, primaryH - at.y)]))
        sendInputInternal(v, nil, nullptr, false, true);
}

// A click lands where it was made. The next reading brings the pointer back.
static void placeNativeClick(NSWindow *window, StreamMetalView *view, NSEvent *e) {
    if (!pointerIsNative()) return;
    followNativePointer(window, view, e.locationInWindow);
    forgetSeenPointer();
}

// In relative mode there is no place to read. A tap that only listens gets each movement on time,
// when the person allowed Accessibility. Without it AppKit's events are used.
static CFMachPortRef gMotionTap = nullptr;
static bool gMotionTapOn = false;
static CGEventRef motionTapped(CGEventTapProxy, CGEventType type, CGEventRef event, void *) {
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        if (gMotionTapOn) CGEventTapEnable(gMotionTap, true);
        return event;
    }
    StreamMetalView *v = gStreamView;
    if (!gMotionTapOn || !v || localUiOwnsInput(NSRunLoop.currentRunLoop.currentMode)) return event;
    oweMotion(rawMouse, CGEventGetDoubleValueField(event, kCGMouseEventDeltaX),
              CGEventGetDoubleValueField(event, kCGMouseEventDeltaY), event);
    sendInputCoalesced(v, nil);
    return event;
}
static bool ensureMotionTap() {
    if (gMotionTap || !AXIsProcessTrusted()) return gMotionTap != nullptr;
    gMotionTap = CGEventTapCreate(kCGSessionEventTap, kCGTailAppendEventTap, kCGEventTapOptionListenOnly,
        CGEventMaskBit(kCGEventMouseMoved) | CGEventMaskBit(kCGEventLeftMouseDragged) |
        CGEventMaskBit(kCGEventRightMouseDragged) | CGEventMaskBit(kCGEventOtherMouseDragged),
        motionTapped, nullptr);
    if (!gMotionTap) return false;
    CGEventTapEnable(gMotionTap, false);
    CFRunLoopSourceRef source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, gMotionTap, 0);
    CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
    CFRelease(source);
    return true;
}
static void syncPointerSources() {
    static dispatch_source_t clock = nullptr;
    static bool ticking = false;
    const bool native = pointerIsNative();
    if (native != ticking) {
        ticking = native;
        forgetSeenPointer();
        if (!clock) {
            clock = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, DISPATCH_TIMER_STRICT, dispatch_get_main_queue());
            dispatch_source_set_event_handler(clock, ^{ readNativePointer(); });
            dispatch_resume(clock);
        }
        dispatch_source_set_timer(clock, native ? DISPATCH_TIME_NOW : DISPATCH_TIME_FOREVER, 2 * NSEC_PER_MSEC, 0);
    }
    const bool stuck = mouseCaptured && relativeMode && ensureMotionTap();
    if (stuck != gMotionTapOn) {
        gMotionTapOn = stuck;
        CGEventTapEnable(gMotionTap, stuck);
    }
}

// The image has to be what is under the pointer, seen now: the scroll may come long after the last
// movement.
static bool scrollsImage(NSWindow *window, NSView *view) {
    const CGRect image = clampBoundsOrFallback(view.bounds, videoArea(view));
    const NSPoint pt = [view convertPoint:[window convertPointFromScreen:NSEvent.mouseLocation] fromView:nil];
    const CGPoint inside = clampPointToRect(pt, image);
    // Kept at an edge, the pointer can be a fraction of a point out.
    if (hypot(inside.x - pt.x, inside.y - pt.y) > 1.0) return false;
    return inFront(window, [view convertPoint:inside toView:nil]);
}
static WheelRate hostWheelRate(NSView *view) {
    // Another Mac turns these units into its own scrolling, and says nothing of its screen.
    if (!hostCursorSync && !hostTraits.known) return {3, 3};
    const CGRect image = clampBoundsOrFallback(view.bounds, videoArea(view));
    ScrollPlace place;
    place.hostWidth = videoSize.width;
    place.imageWidth = image.size.width;
    place.imageHeight = image.size.height;
    place.scale = hostTraits.scale;
    place.lines = hostTraits.wheelLines;
    place.chars = hostTraits.wheelChars;
    place.pages = hostTraits.wheelPages;
    const auto shape = gCursorShapes.find(activeHostCursorHash);
    if (hostCursorSync && shape != gCursorShapes.end()) {
        // The video can be smaller than the screen it shows.
        if (shape->second.srcW) place.hostWidth = shape->second.srcW;
        place.scale = hostScale(shape->second);
    }
    return wheelRate(place);
}
static bool playsGame() { return relativeMode || hostHoldsPointer; }
static void scrolled(NSEvent *e) {
    NSWindow *w = gPlayerWindow;
    StreamMetalView *v = gStreamView;
    if (!w || !v) return;
    if (localUiOwnsInput(NSRunLoop.currentRunLoop.currentMode)) { stopGestures(false); return; }
    wheel(e, hostWheelRate(v), playsGame(), [&] { return scrollsImage(w, v); });
}
static void pinched(NSEvent *e, NSWindow *window, NSView *view) {
    pinch(e.magnification, e.phase, playsGame(), [&] { return scrollsImage(window, view); });
}
// One of the two buttons below while a swipe presses it.
static unsigned swipedButton = 0;
static void swiped(NSEvent *e, NSWindow *window, MTKView *view) {
    const unsigned button = swipeButton(e.deltaX);
    if (!button || playsGame() || !scrollsImage(window, view)) return;
    endTextGesture();
    for (unsigned down : {button, 0u}) {
        swipedButton = down;
        sendInputInternal(view, nil, nullptr, false, true);
    }
}

// AppKit hands over the scrolling once per refresh of the screen too. The same kind of tap hears
// each event when it happens.
static CFMachPortRef gScrollTap = nullptr;
static bool gScrollTapOn = false;
static CGEventRef scrollTapped(CGEventTapProxy, CGEventType type, CGEventRef event, void *) {
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        if (gScrollTapOn) CGEventTapEnable(gScrollTap, true);
    } else if (gScrollTapOn) {
        @autoreleasepool {
            if (NSEvent *e = [NSEvent eventWithCGEvent:event]) scrolled(e);
        }
    }
    return event;
}
static bool ensureScrollTap() {
    if (gScrollTap || !AXIsProcessTrusted()) return gScrollTap != nullptr;
    gScrollTap = CGEventTapCreate(kCGSessionEventTap, kCGTailAppendEventTap, kCGEventTapOptionListenOnly,
        CGEventMaskBit(kCGEventScrollWheel), scrollTapped, nullptr);
    if (!gScrollTap) return false;
    CFRunLoopSourceRef source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, gScrollTap, 0);
    CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
    CFRelease(source);
    return true;
}
static void syncScrollTap(bool closing) {
    static bool closed = false, listening = false;
    closed = closed || closing;
    const bool listen = desktopInput && !closed && !paused && NSApp.active && gPlayerWindow.isKeyWindow;
    if (listen == listening) return;
    listening = listen;
    if (!listen) stopGestures(false);
    gScrollTapOn = listen && ensureScrollTap();
    if (gScrollTap) CGEventTapEnable(gScrollTap, gScrollTapOn);
}

static CFMachPortRef gSysKeyTap = nullptr;
static CFRunLoopSourceRef gSysKeyTapSource = nullptr;
static bool gSysKeyTapWanted = false;
static bool gLoggedTapUnavailable = false;
static bool gTapSwallowed[128];
static bool gTapSwallowedMod[9];

// Layer 1: WindowServer global hotkey lockdown (same mechanism as SDL3 Cocoa_SetWindowKeyboardGrab
// used by Moonlight/Artemis). Requires no Accessibility TCC permission.
typedef int CGSConnectionID;
typedef enum : int {
    kCGSGlobalHotKeyEnable = 0,
    kCGSGlobalHotKeyDisable = 1,
} CGSGlobalHotKeyOperatingMode;

static bool gGlobalHotKeysDisabled = false;
static bool gLoggedCgsHotKeys = false;
static bool gAtExitRegistered = false;

static bool setGlobalHotKeysDisabled(bool disable) {
    using DefaultConnFn = CGSConnectionID (*)(void);
    using SetModeFn = CGError (*)(CGSConnectionID, CGSGlobalHotKeyOperatingMode);
    static DefaultConnFn defaultConn = nullptr;
    static SetModeFn setMode = nullptr;
    static bool resolved = false;
    if (!resolved) {
        resolved = true;
        defaultConn = reinterpret_cast<DefaultConnFn>(dlsym(RTLD_DEFAULT, "_CGSDefaultConnection"));
        if (!defaultConn) {
            defaultConn = reinterpret_cast<DefaultConnFn>(dlsym(RTLD_DEFAULT, "CGSMainConnectionID"));
        }
        setMode = reinterpret_cast<SetModeFn>(dlsym(RTLD_DEFAULT, "CGSSetGlobalHotKeyOperatingMode"));
    }
    if (!defaultConn || !setMode) return false;
    if (gGlobalHotKeysDisabled == disable) return true;
    if (disable && !gAtExitRegistered) {
        gAtExitRegistered = true;
        atexit([] { setGlobalHotKeysDisabled(false); });
    }
    const CGError err = setMode(defaultConn(), disable ? kCGSGlobalHotKeyDisable : kCGSGlobalHotKeyEnable);
    if (err == kCGErrorSuccess) {
        gGlobalHotKeysDisabled = disable;
        if (!gLoggedCgsHotKeys) {
            gLoggedCgsHotKeys = true;
            fprintf(stderr, "sys_keys_cgs=1\n");
            fflush(stderr);
        }
        return true;
    }
    return false;
}

// Layer 2: AppKit presentation options (never uses AutoHideMenuBar/AutoHideDock so cursor hover
// at the top/bottom edge never reveals the macOS menu bar or Dock).
static NSApplicationPresentationOptions resolvePresentationOptions(
    bool inFullscreen, bool active, bool captureSysKeys, bool isNativeSpacesFullscreen) {
    if (!inFullscreen || !active) {
        return NSApplicationPresentationDefault;
    }
    NSApplicationPresentationOptions opts =
        NSApplicationPresentationHideDock | NSApplicationPresentationHideMenuBar;
    if (isNativeSpacesFullscreen) {
        opts |= NSApplicationPresentationFullScreen;
    }
    if (captureSysKeys) {
        opts |= NSApplicationPresentationDisableProcessSwitching |
                NSApplicationPresentationDisableHideApplication |
                NSApplicationPresentationDisableAppleMenu;
    }
    return opts;
}

static constexpr NSWindowStyleMask kWindowedStyleMask =
    NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
    NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
static bool gTrueFullscreen = false;
static bool gFullscreenTransition = false;
static NSRect gSavedWindowedFrame = NSZeroRect;
static bool gHasSavedWindowedFrame = false;
static NSLayoutConstraint *gToastTop = nil;

static void setTrueFullscreen(NSWindow *window, bool enter);
static void togglePlayerFullscreen(NSWindow *window);
static void minimizePlayerWindow(NSWindow *window);

static bool isPlayerFullscreen(NSWindow *window) {
    return gTrueFullscreen || (window && (window.styleMask & NSWindowStyleMaskFullScreen) != 0);
}

// Shape of the image before the first one arrives: the one that was asked for.
static CGSize expectedVideo() {
    if (videoSize.width > 0 && videoSize.height > 0) return videoSize;
    const char *w = getenv("STREAM_CLIENT_WIDTH"), *h = getenv("STREAM_CLIENT_HEIGHT");
    return w && h && atoi(w) > 0 && atoi(h) > 0 ? CGSizeMake(atoi(w), atoi(h)) : CGSizeMake(16, 9);
}
static CGFloat titleHeight(NSWindow *window) {
    return window.frame.size.height - [window contentRectForFrameRect:window.frame].size.height;
}
static void placeFirstTime(NSWindow *window) {
    NSScreen *screen = window.screen ?: NSScreen.mainScreen;
    if (screen) [window setFrame:firstFrame(screen.visibleFrame, expectedVideo(), titleHeight(window)) display:YES];
}

// The next session opens as this one was left. Only a window has a place to remember.
static NSString *const kPlayerFrame = @"StreamPlayer";
static void rememberWindow(NSWindow *window) {
    if (!window || gFullscreenTransition) return;
    const bool full = isPlayerFullscreen(window);
    [NSUserDefaults.standardUserDefaults setBool:full forKey:@"player.fullscreen"];
    if (!full && !inLiveResize && !window.miniaturized) [window saveFrameUsingName:kPlayerFrame];
}

// A window has the shape of the video, without black bars, and keeps it while it is resized. The
// system forgets the shape when the window goes through full screen.
static void fitWindowToVideo(NSWindow *window) {
    if (!window || inLiveResize || gFullscreenTransition || isPlayerFullscreen(window)) return;
    if (videoSize.width <= 0 || videoSize.height <= 0) return;
    window.contentAspectRatio = videoSize;
    NSScreen *screen = window.screen ?: NSScreen.mainScreen;
    if (!screen) return;
    const NSRect next = reshapedFrame(window.frame, videoSize, titleHeight(window), screen.visibleFrame);
    if (NSEqualRects(next, window.frame)) return;
    [window setFrame:next display:YES];
    rememberWindow(window);
}

static void refreshTopInset(NSWindow *window) {
    CGFloat share = 0;
    NSScreen *screen = window.screen;
    if (isPlayerFullscreen(window) && screen.safeAreaInsets.top > 0 && window.frame.size.height > 0) {
        const CGFloat housing = NSMaxY(screen.frame) - screen.safeAreaInsets.top;
        share = fmax(0, NSMaxY(window.frame) - housing) / window.frame.size.height;
    }
    gTopInset.store(float(share), std::memory_order_relaxed);
    if (gToastTop) gToastTop.constant = 14 + share * window.frame.size.height;
}

static void applyPresentationOptions(NSWindow *window) {
    const bool nativeSpaces = window && (window.styleMask & NSWindowStyleMaskFullScreen) != 0;
    const bool inFs = gTrueFullscreen || nativeSpaces;
    const bool active = window && NSApp.active && window.isKeyWindow;
    const bool cap = desktopInput && !paused && shouldCaptureSysShortcuts(window);
    const NSApplicationPresentationOptions opts =
        resolvePresentationOptions(inFs, active, cap, nativeSpaces);
    @try {
        [NSApp setPresentationOptions:opts];
    } @catch (NSException *) {}
}

static void syncFullscreenWindowLevel(NSWindow *window) {
    if (!window || !gTrueFullscreen) return;
    if (NSApp.active && window.isKeyWindow) {
        [window setLevel:NSMainMenuWindowLevel + 1];
        NSScreen *screen = window.screen ?: NSScreen.mainScreen;
        if (screen && !NSEqualRects(window.frame, screen.frame)) {
            [window setFrame:screen.frame display:YES];
            refreshTopInset(window);
        }
    } else {
        [window setLevel:NSNormalWindowLevel];
    }
}

@interface StreamPlayerWindow : NSWindow
@end
@implementation StreamPlayerWindow
-(BOOL)canBecomeKeyWindow { return YES; }
-(BOOL)canBecomeMainWindow { return YES; }
-(void)doCommandBySelector:(SEL)aSelector { (void)aSelector; }
-(void)toggleFullScreen:(id)sender {
    (void)sender;
    togglePlayerFullscreen(self);
}
@end

static CGEventRef sysKeyTapCallback(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void *refcon) {
    (void)proxy;
    (void)refcon;
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        if (gSysKeyTap && gSysKeyTapWanted) {
            CGEventTapEnable(gSysKeyTap, true);
        }
        return event;
    }
    if (type != kCGEventKeyDown && type != kCGEventKeyUp && type != kCGEventFlagsChanged) {
        return event;
    }
    unsigned k = (unsigned)CGEventGetIntegerValueField(event, kCGKeyboardEventKeycode);
    if (k >= 128) return event;
    uint64_t flags = (uint64_t)CGEventGetFlags(event);
    bool isRepeat = (type == kCGEventKeyDown) &&
                    CGEventGetIntegerValueField(event, kCGKeyboardEventAutorepeat) != 0;
    NSWindow *w = gPlayerWindow;
    bool active = desktopInput && w && NSApp.active && w.isKeyWindow && !paused &&
                  shouldCaptureSysShortcuts(w);

    if (type == kCGEventKeyUp) {
        if (!gTapSwallowed[k]) return event;
        gTapSwallowed[k] = false;
        if (active) desktopKeyRaw(w, DesktopKeyKind::KeyUp, k, flags, false, true);
        return nullptr;
    }
    if (type == kCGEventFlagsChanged && k >= 54 && k <= 62 && k != 57) {
        const unsigned idx = k - 54;
        const bool down = modifierFlagIsDown(k, flags);
        if (!down) {
            if (!gTapSwallowedMod[idx]) return event;
            gTapSwallowedMod[idx] = false;
            if (active) desktopKeyRaw(w, DesktopKeyKind::FlagsChanged, k, flags, false, true);
            return nullptr;
        }
        if (!active) return event;
        gTapSwallowedMod[idx] = true;
        desktopKeyRaw(w, DesktopKeyKind::FlagsChanged, k, flags, false, true);
        return nullptr;
    }
    if (type == kCGEventFlagsChanged && k == 57) {
        if (!active) return event;
        desktopKeyRaw(w, DesktopKeyKind::FlagsChanged, k, flags, false, true);
        return nullptr;
    }
    if (!active) return event;
    if (desktopKeyRaw(w, DesktopKeyKind::KeyDown, k, flags, isRepeat, true)) {
        gTapSwallowed[k] = true;
        return nullptr;
    }
    return event;
}

static void ensureSysKeyTap() {
    if (gSysKeyTap) return;
    const CGEventMask mask = CGEventMaskBit(kCGEventKeyDown) |
                             CGEventMaskBit(kCGEventKeyUp) |
                             CGEventMaskBit(kCGEventFlagsChanged);
    gSysKeyTap = CGEventTapCreate(kCGHIDEventTap, kCGHeadInsertEventTap,
                                  kCGEventTapOptionDefault, mask, sysKeyTapCallback, nullptr);
    const char *kind = "hid";
    if (!gSysKeyTap) {
        gSysKeyTap = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap,
                                      kCGEventTapOptionDefault, mask, sysKeyTapCallback, nullptr);
        kind = "session";
    }
    if (!gSysKeyTap) {
        if (!gLoggedTapUnavailable) {
            gLoggedTapUnavailable = true;
            fprintf(stderr, "sys_keys_tap=unavailable\n");
            fflush(stderr);
        }
        return;
    }
    gSysKeyTapSource = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, gSysKeyTap, 0);
    if (!gSysKeyTapSource) {
        CFRelease(gSysKeyTap);
        gSysKeyTap = nullptr;
        if (!gLoggedTapUnavailable) {
            gLoggedTapUnavailable = true;
            fprintf(stderr, "sys_keys_tap=unavailable\n");
            fflush(stderr);
        }
        return;
    }
    gLoggedTapUnavailable = false;
    CFRunLoopAddSource(CFRunLoopGetMain(), gSysKeyTapSource, kCFRunLoopCommonModes);
    CGEventTapEnable(gSysKeyTap, false);
    fprintf(stderr, "sys_keys_tap=%s\n", kind);
    fflush(stderr);
}

static void syncSysKeyTap(NSWindow *window) {
    syncSysShortcutMenu(window);
    const bool want = desktopInput && window && NSApp.active && window.isKeyWindow &&
                      !paused && shouldCaptureSysShortcuts(window);
    setGlobalHotKeysDisabled(want);
    syncFullscreenWindowLevel(window);
    applyPresentationOptions(window);
    if (want) ensureSysKeyTap();
    if (!gSysKeyTap) {
        gSysKeyTapWanted = false;
        memset(gTapSwallowed, 0, sizeof gTapSwallowed);
        memset(gTapSwallowedMod, 0, sizeof gTapSwallowedMod);
        return;
    }
    if (gSysKeyTapWanted != want) {
        gSysKeyTapWanted = want;
        CGEventTapEnable(gSysKeyTap, want);
        if (!want) {
            memset(gTapSwallowed, 0, sizeof gTapSwallowed);
            memset(gTapSwallowedMod, 0, sizeof gTapSwallowedMod);
        }
    }
}

static void teardownSysKeyTap() {
    gSysKeyTapWanted = false;
    memset(gTapSwallowed, 0, sizeof gTapSwallowed);
    memset(gTapSwallowedMod, 0, sizeof gTapSwallowedMod);
    setGlobalHotKeysDisabled(false);
    @try {
        [NSApp setPresentationOptions:NSApplicationPresentationDefault];
    } @catch (NSException *) {}
    if (gSysKeyTap) CGEventTapEnable(gSysKeyTap, false);
    if (gSysKeyTapSource) {
        CFRunLoopRemoveSource(CFRunLoopGetMain(), gSysKeyTapSource, kCFRunLoopCommonModes);
        CFRelease(gSysKeyTapSource);
        gSysKeyTapSource = nullptr;
    }
    if (gSysKeyTap) {
        CFMachPortInvalidate(gSysKeyTap);
        CFRelease(gSysKeyTap);
        gSysKeyTap = nullptr;
    }
}

static void installInput(NSWindow *window) {
    desktopInput = enabledFlag("STREAM_DESKTOP_INPUT");
    sysShortcutMode = parseSysShortcutMode(getenv("STREAM_CAPTURE_SYS_KEYS"));
    cmdAsControl = enabledFlag("STREAM_CMD_AS_CTRL");
    macShortcuts = enabledFlag("STREAM_MAC_SHORTCUTS");
    hostHoldsPointerFn = [] { return hostHoldsPointer; };
    keyboardFocusedFn = [] { NSWindow *w = gPlayerWindow; return w && NSApp.active && w.isKeyWindow; };
    onHostTraitsChanged = syncCapsLock;
    rawMouse = enabledFlag("STREAM_MOUSE_RAW");
    isWindowFullscreenFn = isPlayerFullscreen;
    onFullscreenToggle = togglePlayerFullscreen;
    onMinimizeWindow = minimizePlayerWindow;
    onSysShortcutStateChanged = syncSysKeyTap;
    gPlayerWindow = window;
    const char *mode = getenv("STREAM_MOUSE");
    initialRelative = mode && !strcmp(mode, "relative");
    autoMouse = autoOffered = mode && !strcmp(mode, "auto");
    const char *session = getenv("STREAM_SESSION_MODE");
    gameSession = session && !strcmp(session, "game");
    canConfinePointerFn = canConfinePointer;
    autoWantsRelativeFn = autoWantsRelative;
    relativeMode = initialRelative || (autoMouse && autoWantsRelative());
    absolute = !relativeMode;
    mouse = (mode && !strcmp(mode, "absolute")) || initialRelative || autoMouse;
    pad = !desktopInput && enabledFlag("STREAM_PAD");
    mic = enabledFlag("STREAM_MIC_GRANTED");
    emitInput = mouse || pad || mic;
    window.acceptsMouseMovedEvents = mouse;
    onCursorStateChanged = handleCursorStateChanged;
    shouldHideOsCursorWhenCapturedFn = shouldHideOsCursorWhenCaptured;
    onMouseCaptureSync = syncMouseCaptureForWindow;
    onToastMessage = showMouseToast;
    onMicChanged = [](NSWindow *w) { sendInput((MTKView *)w.contentView); };
    if (mic) window.title = @"Stream · Microfone ativo · F8 silencia";
    if (desktopInput) { inputTitle(window); commandMenu(); syncSysKeyTap(window); }
    NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
    [nc addObserverForName:NSApplicationDidBecomeActiveNotification object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *) {
        if (gFullscreenTransition) return;
        syncSysKeyTap(window);
        if (desktopInput) inputTitle(window);
        syncMouseCaptureForWindow(window);
        syncCapsLock();
        handleCursorStateChanged();
    }];
    [nc addObserverForName:NSApplicationDidResignActiveNotification object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *) {
        if (gFullscreenTransition) return;
        pendingNonClientActivate = false;
        if (desktopInput) { resetDesktop(); padsInput(false); inputTitle(window); }
        else setMouseCapturedState(false);
        syncSysKeyTap(window);
        handleCursorStateChanged();
    }];
    [nc addObserverForName:NSApplicationWillTerminateNotification object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *) {
        syncScrollTap(true);
        rememberWindow(window);
        setMouseCapturedState(false);
        teardownSysKeyTap();
        stopAsyncInputWriter();
    }];
    [NSEvent addLocalMonitorForEventsMatchingMask:(NSEventMaskScrollWheel|NSEventMaskMagnify|NSEventMaskSwipe|NSEventMaskOtherMouseDown|NSEventMaskOtherMouseUp|NSEventMaskOtherMouseDragged|NSEventMaskFlagsChanged|NSEventMaskKeyDown|NSEventMaskKeyUp|NSEventMaskMouseMoved|NSEventMaskLeftMouseDragged|NSEventMaskRightMouseDragged|NSEventMaskLeftMouseDown|NSEventMaskLeftMouseUp|NSEventMaskRightMouseDown|NSEventMaskRightMouseUp)
      handler:^NSEvent *(NSEvent *e) {
        bool isKeyEvent = (e.type == NSEventTypeKeyDown || e.type == NSEventTypeKeyUp || e.type == NSEventTypeFlagsChanged);
        if (!NSApp.active || !window.isKeyWindow || (isKeyEvent ? (e.window != nil && e.window != window) : (e.window != window))) return e;
        if (e.type == NSEventTypeKeyDown || e.type == NSEventTypeKeyUp || e.type == NSEventTypeFlagsChanged) {
            if (desktopInput) return desktopKey(window, e) ? nil : e;
            if (e.type == NSEventTypeFlagsChanged) return e;
            bool down = e.type == NSEventTypeKeyDown;
            const auto local = NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift;
            if (down && !e.isARepeat && e.keyCode == 31 && (e.modifierFlags & local) == local) {
                toggleOverlayState();
                return nil;
            }
            if (down && !e.isARepeat && (e.keyCode == 7 || e.keyCode == 3) && (e.modifierFlags & local) == local) {
                if (onFullscreenToggle) onFullscreenToggle(window);
                else [window toggleFullScreen:nil];
                return nil;
            }
            if (mouse && down && !e.isARepeat && e.keyCode == 6 && (e.modifierFlags & local) == local) {
                setPausedState(window, !paused, true);
                return nil;
            }
            if (mouse && !paused && down && !e.isARepeat && e.keyCode == 46 && (e.modifierFlags & local) == local) {
                toggleMouseMode(window);
                return nil;
            }
            if (mouse && down && !e.isARepeat && e.keyCode == 12 && (e.modifierFlags & local) == local) {
                [window close];
                return nil;
            }
            if (down && e.keyCode == 53) { [window close]; return nil; }
            if (mic && down && !e.isARepeat && e.keyCode == 100) {
                toggleMic(window);
                window.title = muted ? @"Stream · Microfone silenciado · F8 liga" : @"Stream · Microfone ativo · F8 silencia";
                return nil;
            }
            const unsigned short codes[] = {13, 0, 1, 2, 49, 14, 3};
            if (mouse && !paused) for (int i = 0; i < 7; i++) if (e.keyCode == codes[i]) {
                if (!down) keys &= ~(1 << i);
                else if (!e.isARepeat) keys |= 1 << i;
                sendInput((MTKView *)window.contentView, nil, false);
                return nil;
            }
        } else if (e.type == NSEventTypeLeftMouseUp || e.type == NSEventTypeRightMouseUp || e.type == NSEventTypeOtherMouseUp) {
            if (consumeSwallowedMouseUp(e)) return nil;
            if (paused) return e;
            if (mouse) {
                StreamMetalView *mv = (StreamMetalView *)window.contentView;
                const unsigned button = buttonBit(e);
                if (pointerRoams() && !(gVisit.held & button)) {
                    forgetSeenPointer(); // a drag from outside ends here: the pointer may come in now
                    return e;
                }
                if ([mv isKindOfClass:StreamMetalView.class]) {
                    placeNativeClick(window, mv, e);
                    NSPoint pt = (mouseCaptured && hasVirtualCursor)
                        ? NSMakePoint(virtualCursorPt.x, virtualCursorPt.y)
                        : [mv convertPoint:e.locationInWindow fromView:nil];
                    [mv enforceCursorForPoint:pt force:NO];
                }
                hasPendingMousePt = false;
                lastMouseSent = CACurrentMediaTime();
                sendInput((MTKView *)window.contentView, e, false);
                gVisit.held &= ~button;
            }
        } else if (e.type == NSEventTypeLeftMouseDown || e.type == NSEventTypeRightMouseDown || e.type == NSEventTypeOtherMouseDown) {
            StreamMetalView *mv = (StreamMetalView *)window.contentView;
            if (paused) {
                if ([mv isKindOfClass:StreamMetalView.class] && handleClickToRecapture(window, mv, e)) {
                    return nil;
                }
                return e;
            }
            if (mouse && [mv isKindOfClass:StreamMetalView.class]) {
                NSPoint pt = [mv convertPoint:e.locationInWindow fromView:nil];
                if (!NSPointInRect(pt, mv.bounds) && !mouseCaptured) {
                    pendingNonClientActivate = true;
                    return e;
                }
                if (pendingNonClientActivate && NSPointInRect(pt, mv.bounds)) {
                    pendingNonClientActivate = false;
                    virtualCursorPt = clampPointToRect(CGPointMake(pt.x, pt.y),
                        clampBoundsOrFallback(mv.bounds, videoArea(mv)));
                    hasVirtualCursor = true;
                    syncMouseCaptureForWindow(window);
                }
                // A click beside the image is for this Mac.
                if (!gVisit.press(buttonBit(e), !pointerRoams() || clickInImage(mv, e.locationInWindow))) return e;
                placeNativeClick(window, mv, e);
                NSPoint curPt = (mouseCaptured && hasVirtualCursor)
                    ? NSMakePoint(virtualCursorPt.x, virtualCursorPt.y)
                    : pt;
                [mv enforceCursorForPoint:curPt force:NO];
                hasPendingMousePt = false;
                lastMouseSent = CACurrentMediaTime();
                endTextGesture();
                sendInput((MTKView *)window.contentView, e, false);
            }
        } else if (paused) {
            return e;
        } else if (e.type == NSEventTypeScrollWheel) {
            if (desktopInput && !gScrollTapOn) scrolled(e);
        } else if (e.type == NSEventTypeMagnify) {
            if (desktopInput) pinched(e, window, window.contentView);
        } else if (e.type == NSEventTypeSwipe) {
            if (desktopInput) swiped(e, window, (MTKView *)window.contentView);
        } else if (e.type == NSEventTypeMouseMoved || e.type == NSEventTypeLeftMouseDragged ||
                   e.type == NSEventTypeRightMouseDragged || e.type == NSEventTypeOtherMouseDragged) {
            if (mouse) {
                StreamMetalView *mv = (StreamMetalView *)window.contentView;
                if ([mv isKindOfClass:StreamMetalView.class]) {
                    if (pendingNonClientActivate) {
                        NSPoint pt = [mv convertPoint:e.locationInWindow fromView:nil];
                        if (NSPointInRect(pt, mv.bounds) && NSEvent.pressedMouseButtons == 0) {
                            pendingNonClientActivate = false;
                            virtualCursorPt = clampPointToRect(CGPointMake(pt.x, pt.y),
                                clampBoundsOrFallback(mv.bounds, videoArea(mv)));
                            hasVirtualCursor = true;
                            syncMouseCaptureForWindow(window);
                        } else {
                            return e;
                        }
                    }
                    if (!mouseCaptured && !inLiveResize) {
                        syncMouseCaptureForWindow(window);
                    }
                    if (gMotionTapOn) return e;
                    if (pointerIsNative()) {
                        readNativePointer();
                        return e;
                    }
                    if (relativeMode) {
                        oweMouse(rawMouse, e);
                    } else if (mouseCaptured) {
                        CGRect bounds = clampBoundsOrFallback(mv.bounds, videoArea(mv));
                        if (!hasVirtualCursor) {
                            virtualCursorPt = CGPointMake(CGRectGetMidX(bounds), CGRectGetMidY(bounds));
                            hasVirtualCursor = true;
                        }
                        const CGVector motion = mouseDelta(e.deltaX, e.deltaY);
                        virtualCursorPt = advanceVirtualCursor(virtualCursorPt, motion.dx, motion.dy, bounds, mv.isFlipped);
                        if (hostCursorSync && hostCursorVisible) {
                            warpCursorCoalesced(window, mv, virtualCursorPt);
                        }
                    }
                    if (!mouseCaptured) {
                        NSPoint curPt = [mv convertPoint:e.locationInWindow fromView:nil];
                        [mv enforceCursorForPoint:curPt force:NO];
                    }
                } else if (relativeMode) {
                    oweMouse(rawMouse, e);
                }
                sendInputCoalesced((MTKView *)window.contentView, e);
            }
        }
        return e;
    }];
}

static GCMotion *ownedMotion;
static void stopMotion() {
    if (ownedMotion) { ownedMotion.sensorsActive = NO; ownedMotion = nil; }
}
static void extraInput(GCController *controller, uint8_t *packet, bool active) {
    static __weak GCController *last;
    static double previous = 0, fx = 0, fy = 0;
    static float tx = 0, ty = 0;
    static bool tracked = false;
    static const bool gyro = enabledFlag("STREAM_GYRO"), touch = enabledFlag("STREAM_TOUCHPAD");
    if (!gyro && !touch) return;
    if (last != controller || !active || !controller || absolute) {
        stopMotion(); last = controller; previous = 0; tracked = false; fx = fy = 0;
        if (!active || !controller || absolute) return;
    }
    double now = CACurrentMediaTime(), dt = previous ? fmin(now - previous, .04) : 0; previous = now;
    GCMotion *motion = controller.motion;
    if (gyro && motion && motion.hasRotationRate) {
        if (motion.sensorsRequireManualActivation && !motion.sensorsActive) {
            motion.sensorsActive = YES; ownedMotion = motion;
        }
        GCRotationRate r = motion.rotationRate;
        if (isfinite(r.y) && fabs(r.y) > .025) fx -= fmax(-10., fmin(10., r.y)) * dt * 420;
        if (isfinite(r.x) && fabs(r.x) > .025) fy -= fmax(-10., fmin(10., r.x)) * dt * 420;
    }
    GCExtendedGamepad *g = controller.extendedGamepad;
    if (touch && [g isKindOfClass:GCDualShockGamepad.class]) {
        GCDualShockGamepad *ds = (GCDualShockGamepad *)g;
        float x = ds.touchpadPrimary.xAxis.value, y = ds.touchpadPrimary.yAxis.value;
        bool contact = (x != 0 || y != 0);
        if (contact && tracked && fabs(x - tx) < .5 && fabs(y - ty) < .5) {
            fx += (x - tx) * 550; fy -= (y - ty) * 550;
        }
        tracked = contact; tx = x; ty = y;
        if (ds.touchpadButton.pressed) packet[15] |= 1;
        if (ds.touchpadSecondary.xAxis.value != 0 || ds.touchpadSecondary.yAxis.value != 0) packet[15] |= 2;
    }
    posX += (int)fx; posY += (int)fy; fx -= trunc(fx); fy -= trunc(fy);
}

static void sendInputInternal(MTKView *view, NSEvent *event, const NSPoint *explicitWinPt, bool heartbeat,
                              bool moveOnly) {
    static unsigned sentButtons = 0;
    unsigned held = 0;
    if (!emitInput) return;
    uint8_t packet[24] = {};
    const bool active = view.window.isKeyWindow && NSApp.active && !paused;
    const bool typing = active && !(heartbeat && localUiOwnsInput(NSRunLoop.currentRunLoop.currentMode));
    if (desktopInput && heartbeat) {
        keyReport(typing ? 3 : 2);
        padsInput(active);
    }
    if (!typing) keys = 0;
    packet[4] = 10; packet[5] = keys; packet[14] = typing || (active && pad); packet[17] = muted;
    if (active && mouse) {
        NSPoint winPt = explicitWinPt ? *explicitWinPt
            : (event ? event.locationInWindow : view.window.mouseLocationOutsideOfEventStream);
        NSPoint pt = (!relativeMode && mouseCaptured && hasVirtualCursor)
            ? NSMakePoint(virtualCursorPt.x, virtualCursorPt.y)
            : [view convertPoint:winPt fromView:nil];
        NSRect image = view.bounds;
        if (!relativeMode) {
            packet[16] = 1;
            image = clampBoundsOrFallback(view.bounds, videoArea(view));
        }
        if (mouseCaptured || grabbed || NSPointInRect(pt, image)) {
            unsigned buttons = !typing ? 0 : moveOnly ? sentButtons
                : pointerButtons(unsigned(NSEvent.pressedMouseButtons),
                    event ? event.type : NSEventTypeApplicationDefined, event ? event.buttonNumber : -1);
            // In a window the hardware also reports the presses made outside the image.
            if (typing && !moveOnly && windowFreesPointer()) buttons = gVisit.held &= buttons;
            held = buttons;
            packet[15] = buttons & 3;
            if (desktopInput) packet[18] = (buttons | swipedButton) & 28;
            if (!relativeMode && image.size.width > 0 && image.size.height > 0) {
                double nx = fmin(1.0, fmax(0.0, (pt.x - NSMinX(image)) / image.size.width));
                double rawY = (pt.y - NSMinY(image)) / image.size.height;
                double ny = fmin(1.0, fmax(0.0, view.isFlipped ? rawY : 1.0 - rawY));
                posX = (uint32_t)llround(nx * 65535.0);
                posY = (uint32_t)llround(ny * 65535.0);
            }
        } else if (!relativeMode) {
            packet[14] = 0; packet[5] = 0;
        }
    }
    sentButtons = held;
    if (pad) {
        GCController *controller = GCController.controllers.firstObject;
        extraInput(controller, packet, active);
        simplePad(active ? controller.extendedGamepad : nil, packet);
    }
    reportPointer(packet, seqNo, active && mouse && relativeMode);
}

static void sendInput(MTKView *view, NSEvent *event, bool heartbeat) {
    sendInputInternal(view, event, nullptr, heartbeat);
}

static std::mutex gate;
static std::condition_variable renderWake;
// Zero-queue 1-slot mailbox: always present the newest decoded frame immediately.
static CVPixelBufferRef latest = nullptr;
static CFTimeInterval latestEnqueueTime = 0;
static std::atomic_bool hasPendingFrame{false};
static std::atomic_bool renderNeedsRedraw{false};
static std::atomic_bool useDirectRenderThread{false};
static std::atomic_bool drawPending = false;
static std::atomic_bool done = false;
static std::atomic_int failure = 0;
static unsigned decoded = 0, replaced = 0;
static std::atomic_uint submitted{0};
static std::atomic_uint unavailable{0};
static std::thread gRenderThread;
static std::atomic_uint completed{0}, gpuErrors{0};
static std::atomic<uint64_t> streamBytes{0};
static std::atomic<uint64_t> rxPacketCount{0};
static std::atomic<uint64_t> decodeErrorCount{0};
// Set until the first image of a session is on screen.
static std::atomic<bool> announceImage{true};
static std::atomic<uint32_t> decodeUsEma{0};
static std::atomic<int> activeCodecId{0};
static std::atomic<bool> activeHdr{false};
static std::atomic<bool> activeYuv444{false};
static std::atomic<bool> loggedYuv444{false};
static bool closed = false;
static std::atomic_uint redraws{0};
static std::atomic_uint redrawn{0};

// Fixed-size latency histogram: 0.1 ms buckets up to 100 ms plus one overflow bucket.
// Memory does not grow with the session and percentiles cover every sample.
struct StageHistogram {
    static constexpr size_t kBuckets = 1000;
    std::vector<uint32_t> buckets = std::vector<uint32_t>(kBuckets + 1, 0);
    uint64_t count = 0;
    double sum = 0.0;
    double peak = 0.0;

    void add(double ms) {
        if (!(ms >= 0.0)) ms = 0.0;
        ++buckets[ms >= kBuckets / 10.0 ? kBuckets : size_t(ms * 10.0)];
        ++count;
        sum += ms;
        peak = std::max(peak, ms);
    }
    double avg() const { return count ? sum / double(count) : 0.0; }
    // Upper edge of the bucket that holds the percentile, never above the real maximum.
    double percentile(double pct) const {
        if (!count) return 0.0;
        const uint64_t rank = std::max<uint64_t>(1, uint64_t(ceil(double(count) * pct / 100.0)));
        uint64_t seen = 0;
        for (size_t i = 0; i < kBuckets; ++i) {
            seen += buckets[i];
            if (seen >= rank) return std::min(peak, double(i + 1) / 10.0);
        }
        return peak;
    }
    void reset() {
        std::fill(buckets.begin(), buckets.end(), 0);
        count = 0;
        sum = peak = 0.0;
    }
};

struct StageStats {
    static constexpr double kWindowSeconds = 60.0;
    std::mutex mu;
    CFTimeInterval firstDecodeAt = 0;
    CFTimeInterval lastDecodeAt = 0;
    CFTimeInterval firstRenderAt = 0;
    CFTimeInterval lastRenderAt = 0;
    CFTimeInterval windowStart = 0;
    unsigned windowSuperseded = 0;
    bool summaryPrinted = false;
    StageHistogram decodeAll, queueAll, renderAll;
    StageHistogram decodeWin, queueWin, renderWin;

    void recordDecode(double ms, CFTimeInterval now) {
        std::lock_guard<std::mutex> g(mu);
        if (firstDecodeAt == 0) firstDecodeAt = now;
        lastDecodeAt = now;
        decodeAll.add(ms);
        decodeWin.add(ms);
    }
    void recordQueueAndRender(double qMs, double rMs, CFTimeInterval now) {
        std::lock_guard<std::mutex> g(mu);
        if (firstRenderAt == 0) firstRenderAt = now;
        lastRenderAt = now;
        queueAll.add(qMs);
        renderAll.add(rMs);
        queueWin.add(qMs);
        renderWin.add(rMs);
    }
    static double rate(const StageHistogram &h, CFTimeInterval first, CFTimeInterval last) {
        const double span = last - first;
        return (span > 0.05 && h.count > 1) ? double(h.count - 1) / span : 0.0;
    }
    // One line per minute, so a long session shows when it got worse and not only an average.
    void maybePrintWindow(CFTimeInterval now, unsigned superseded) {
        std::lock_guard<std::mutex> g(mu);
        if (windowStart == 0) {
            windowStart = now;
            windowSuperseded = superseded;
            return;
        }
        const double span = now - windowStart;
        if (span < kWindowSeconds) return;
        fprintf(stderr, "player_stats span_s=%.1f decoded=%llu rendered=%llu superseded=%u rx_fps=%.2f render_fps=%.2f decode_avg_ms=%.2f decode_p95_ms=%.2f decode_p99_ms=%.2f decode_max_ms=%.2f queue_avg_ms=%.2f queue_p95_ms=%.2f queue_p99_ms=%.2f queue_max_ms=%.2f render_avg_ms=%.2f render_p95_ms=%.2f render_p99_ms=%.2f render_max_ms=%.2f\n",
            span, decodeWin.count, renderWin.count, superseded - windowSuperseded,
            double(decodeWin.count) / span, double(renderWin.count) / span,
            decodeWin.avg(), decodeWin.percentile(95), decodeWin.percentile(99), decodeWin.peak,
            queueWin.avg(), queueWin.percentile(95), queueWin.percentile(99), queueWin.peak,
            renderWin.avg(), renderWin.percentile(95), renderWin.percentile(99), renderWin.peak);
        fflush(stderr);
        decodeWin.reset();
        queueWin.reset();
        renderWin.reset();
        windowStart = now;
        windowSuperseded = superseded;
    }
    // Reached from the end of the stream and from closing the window; only the first prints.
    void printSummary() {
        std::lock_guard<std::mutex> g(mu);
        if (summaryPrinted) return;
        summaryPrinted = true;
        const double dAvg = decodeAll.avg(), qAvg = queueAll.avg(), rAvg = renderAll.avg();
        fprintf(stderr, "VideoToolbox decoded=%u submitted=%u superseded=%u status=%d completed=%u unavailable=%u gpuErrors=%u rx_fps=%.2f render_fps=%.2f decode_avg_ms=%.2f decode_p95_ms=%.2f decode_p99_ms=%.2f queue_avg_ms=%.2f queue_p95_ms=%.2f queue_p99_ms=%.2f render_avg_ms=%.2f render_p95_ms=%.2f render_p99_ms=%.2f client_total_ms=%.2f\n",
            decoded, submitted.load(), replaced, failure.load(), completed.load(), unavailable.load(), gpuErrors.load(),
            rate(decodeAll, firstDecodeAt, lastDecodeAt), rate(renderAll, firstRenderAt, lastRenderAt),
            dAvg, decodeAll.percentile(95), decodeAll.percentile(99),
            qAvg, queueAll.percentile(95), queueAll.percentile(99),
            rAvg, renderAll.percentile(95), renderAll.percentile(99), dAvg + qAvg + rAvg);
        fflush(stderr);
    }
};
static StageStats gStageStats;

static void requestDraw(MTKView *view) {
    if (useDirectRenderThread.load(std::memory_order_acquire)) {
        renderWake.notify_one();
        return;
    }
    if (drawPending.exchange(true)) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        drawPending = false;
        {
            std::lock_guard<std::mutex> guard(gate);
            if (!latest && !done.load()) return;
        }
        [view draw];
    });
}

static bool enqueueFrame(CVPixelBufferRef pixel) {
    {
        std::lock_guard<std::mutex> guard(gate);
        if (closed) { CVPixelBufferRelease(pixel); return false; }
        if (latest) { CVPixelBufferRelease(latest); ++replaced; }
        latest = pixel;
        latestEnqueueTime = CACurrentMediaTime();
        hasPendingFrame.store(true, std::memory_order_release);
        ++decoded;
    }
    if (useDirectRenderThread.load(std::memory_order_acquire)) {
        renderWake.notify_one();
    }
    return true;
}

static void closeFrames() {
    {
        std::lock_guard<std::mutex> guard(gate);
        closed = true;
        hasPendingFrame.store(false, std::memory_order_release);
        if (latest) { CVPixelBufferRelease(latest); latest = nullptr; ++replaced; }
    }
    renderWake.notify_all();
}

// Annex-B start-code parser & AVCC/HVCC builder for direct VideoToolbox decode.
struct AnnexBNal {
    const uint8_t *ptr;
    size_t len;
};

static void parseAnnexBNalus(const uint8_t *data, size_t len, std::vector<AnnexBNal> &out) {
    out.clear();
    size_t i = 0;
    size_t nalStart = SIZE_MAX;
    while (i + 3 <= len) {
        const uint8_t *z = static_cast<const uint8_t *>(memchr(data + i, 0, len - 2 - i));
        if (!z) break;
        i = size_t(z - data);
        size_t sc = 0;
        if (data[i + 1] == 0 && data[i + 2] == 1) sc = 3;
        else if (i + 4 <= len && data[i + 1] == 0 && data[i + 2] == 0 && data[i + 3] == 1) sc = 4;
        if (sc) {
            if (nalStart != SIZE_MAX && i > nalStart) {
                out.push_back({data + nalStart, i - nalStart});
            }
            i += sc;
            nalStart = i;
        } else {
            ++i;
        }
    }
    if (nalStart != SIZE_MAX && nalStart < len) {
        out.push_back({data + nalStart, len - nalStart});
    }
}

struct AvccBufferPool {
    std::mutex mu;
    std::vector<std::vector<uint8_t> *> freeList;
    std::vector<uint8_t> *acquire() {
        std::lock_guard<std::mutex> g(mu);
        if (!freeList.empty()) {
            auto *v = freeList.back();
            freeList.pop_back();
            v->clear();
            return v;
        }
        return new std::vector<uint8_t>();
    }
    void release(std::vector<uint8_t> *v) {
        std::lock_guard<std::mutex> g(mu);
        if (freeList.size() < 8) freeList.push_back(v);
        else delete v;
    }
    ~AvccBufferPool() {
        for (auto *v : freeList) delete v;
    }
};
static AvccBufferPool gAvccPool;
static void releaseAvccBlock(void *refCon, void *, size_t) {
    if (refCon) gAvccPool.release(static_cast<std::vector<uint8_t> *>(refCon));
}

static bool buildAvccFrame(uint8_t codecId, const uint8_t *data, size_t len,
                           std::vector<std::vector<uint8_t>> &paramSets,
                           bool &psChanged, std::vector<uint8_t> &avccOut,
                           std::vector<AnnexBNal> &nalusScratch) {
    avccOut.clear();
    psChanged = false;
    parseAnnexBNalus(data, len, nalusScratch);
    if (nalusScratch.empty()) return false;
    const size_t required = (codecId == 2) ? 3 : 2;
    if (paramSets.size() != required) paramSets.resize(required);
    auto updatePs = [&](size_t idx, const AnnexBNal &nal) {
        if (paramSets[idx].size() != nal.len || memcmp(paramSets[idx].data(), nal.ptr, nal.len) != 0) {
            paramSets[idx].assign(nal.ptr, nal.ptr + nal.len);
            psChanged = true;
        }
    };
    for (const auto &nal : nalusScratch) {
        if (nal.len == 0) continue;
        if (codecId == 1) {
            uint8_t t = nal.ptr[0] & 0x1F;
            if (t == 7) { updatePs(0, nal); continue; }
            if (t == 8) { updatePs(1, nal); continue; }
            if (t == 9) continue; // AUD
        } else if (codecId == 2) {
            uint8_t t = (nal.ptr[0] >> 1) & 0x3F;
            if (t == 32) { updatePs(0, nal); continue; }
            if (t == 33) { updatePs(1, nal); continue; }
            if (t == 34) { updatePs(2, nal); continue; }
            if (t == 35) continue; // AUD
        }
        uint32_t beLen = htonl((uint32_t)nal.len);
        size_t off = avccOut.size();
        avccOut.resize(off + 4 + nal.len);
        memcpy(avccOut.data() + off, &beLen, 4);
        memcpy(avccOut.data() + off + 4, nal.ptr, nal.len);
    }
    return true;
}

static bool buildAvccFrame(uint8_t codecId, const uint8_t *data, size_t len,
                           std::vector<std::vector<uint8_t>> &paramSets,
                           bool &psChanged, std::vector<uint8_t> &avccOut) {
    std::vector<AnnexBNal> nalus;
    return buildAvccFrame(codecId, data, len, paramSets, psChanged, avccOut, nalus);
}

static bool readExactFd(int fd, void *buf, size_t count) {
    size_t offset = 0;
    uint8_t *dst = (uint8_t *)buf;
    while (offset < count) {
        ssize_t n = read(fd, dst + offset, count - offset);
        if (n == 0) return false;
        if (n < 0) {
            if (errno == EINTR) continue;
            return false;
        }
        offset += (size_t)n;
    }
    return true;
}

static void setHostTraits(const HostTraits &traits) {
    hostTraits = traits;
    if (onHostTraitsChanged) onHostTraitsChanged();
}

static void forgetHostCursor() {
    hostCursorSync = false;
    hostCursorVisible = true;
    hostHoldsPointer = false;
    setHostTraits({});
    handleCursorStateChanged();
    followHostPointer(gPlayerWindow);
}

// The pointer comes back where the other computer left it.
static void setHostHold(bool held, uint16_t x, uint16_t y) {
    hostHoldsPointer = held;
    StreamMetalView *v = gStreamView;
    if (held || !autoMouse || !relativeMode || !v) return;
    keepPlace(v, clampPointToRect(imagePoint(v, CGPointMake(x / 65535.0, y / 65535.0)),
                                  clampBoundsOrFallback(v.bounds, videoArea(v))));
}

static void readCursorStream(int fd) {
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    bool loggedActive = false;
    std::vector<uint8_t> buf;
    for (;;) {
        uint8_t lenBytes[4];
        if (!readExactFd(fd, lenBytes, 4)) break;
        const uint32_t len = uint32_t(lenBytes[0]) | (uint32_t(lenBytes[1]) << 8) |
                             (uint32_t(lenBytes[2]) << 16) | (uint32_t(lenBytes[3]) << 24);
        if (len == 0) { // The cursor channel is gone: the pointer is in the video again.
            dispatch_async(dispatch_get_main_queue(), ^{ forgetHostCursor(); });
            continue;
        }
        if (len > 300000) break; // A 256x256 pointer takes 262,165 bytes.
        buf.resize(len);
        if (!readExactFd(fd, buf.data(), len)) break;
        ParsedCursorMsg parsed{};
        if (!parseCursorMessage(buf.data(), buf.size(), parsed)) continue;
        const uint8_t tag = parsed.tag;
        const uint64_t hash = parsed.hash;
        const uint16_t w = parsed.width, h = parsed.height;
        const uint16_t hotX = parsed.hotX, hotY = parsed.hotY;
        const uint16_t srcW = parsed.srcW, srcH = parsed.srcH;
        const bool held = parsed.held;
        const uint16_t atX = parsed.x, atY = parsed.y;
        const HostTraits traits = parsed.traits;
        NSData *rgbaData = (tag == 4 && parsed.rgba && parsed.rgbaLen > 0)
            ? [NSData dataWithBytes:parsed.rgba length:parsed.rgbaLen]
            : nil;
        if (tag == 1 && !loggedActive) {
            loggedActive = true;
            fprintf(stderr, "cursor_sync=1\n");
            fflush(stderr);
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            if (tag == 1) {
                hostCursorSync = true;
            } else if (tag == 2) {
                hostCursorSync = true;
                hostCursorVisible = false;
            } else if (tag == 3) {
                hostCursorSync = true;
                if (gCursorShapes.find(hash) != gCursorShapes.end()) {
                    activeHostCursorHash = hash;
                    hostCursorVisible = true;
                }
            } else if (tag == 4 && rgbaData && rgbaData.length == size_t(w) * size_t(h) * 4) {
                hostCursorSync = true;
                if (gCursorShapes.find(hash) == gCursorShapes.end()) {
                    while (gCursorShapes.size() >= 32 && !gCursorShapeOrder.empty()) {
                        uint64_t oldest = gCursorShapeOrder.front();
                        gCursorShapeOrder.erase(gCursorShapeOrder.begin());
                        gCursorShapes.erase(oldest);
                    }
                    StoredCursorShape shape{};
                    shape.hash = hash;
                    shape.width = w;
                    shape.height = h;
                    shape.hotX = hotX;
                    shape.hotY = hotY;
                    shape.srcW = srcW;
                    shape.srcH = srcH;
                    const uint8_t *bytes = static_cast<const uint8_t *>(rgbaData.bytes);
                    shape.rgba.assign(bytes, bytes + rgbaData.length);
                    gCursorShapes[hash] = std::move(shape);
                    gCursorShapeOrder.push_back(hash);
                }
                activeHostCursorHash = hash;
                hostCursorVisible = true;
            } else if (tag == 5) {
                hostCursorSync = true;
                setHostHold(held, atX, atY);
            } else if (tag == 6) {
                setHostTraits(traits);
            }
            handleCursorStateChanged();
            followHostPointer(gPlayerWindow);
        });
    }
    dispatch_async(dispatch_get_main_queue(), ^{ forgetHostCursor(); });
    close(fd);
}

static AVPixelFormat selectFormat(AVCodecContext *, const AVPixelFormat *list) {
    for (const AVPixelFormat *p = list; *p != AV_PIX_FMT_NONE; ++p) {
        if (*p == AV_PIX_FMT_VIDEOTOOLBOX) return *p;
    }
    for (const AVPixelFormat *p = list; *p != AV_PIX_FMT_NONE; ++p) {
        switch (*p) {
            case AV_PIX_FMT_NV12:
            case AV_PIX_FMT_YUV420P:
            case AV_PIX_FMT_YUVJ420P:
            case AV_PIX_FMT_YUV420P10LE:
            case AV_PIX_FMT_P010LE:
            case AV_PIX_FMT_YUV444P:
            case AV_PIX_FMT_YUVJ444P:
            case AV_PIX_FMT_YUV444P10LE:
            case AV_PIX_FMT_BGRA:
                return *p;
            default:
                break;
        }
    }
    return list[0];
}

static CVPixelBufferRef cvPixelBufferFromAvFrame(AVFrame *frame) {
    if (!frame || frame->width <= 0 || frame->height <= 0) return nullptr;
    if (frame->format == AV_PIX_FMT_VIDEOTOOLBOX && frame->data[3]) {
        return CVPixelBufferRetain((CVPixelBufferRef)frame->data[3]);
    }
    const int w = frame->width;
    const int h = frame->height;
    const bool fullRange = (frame->color_range == AVCOL_RANGE_JPEG ||
                            frame->format == AV_PIX_FMT_YUVJ420P ||
                            frame->format == AV_PIX_FMT_YUVJ444P);
    OSType cvFmt = 0;
    bool is420Planar8 = false, isNV12 = false, is420Planar10 = false, isP010 = false;
    bool is444Planar8 = false, is444Planar10 = false, isBGRA = false;
    switch (frame->format) {
        case AV_PIX_FMT_NV12:
            cvFmt = fullRange ? kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
                              : kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
            isNV12 = true;
            break;
        case AV_PIX_FMT_YUV420P:
        case AV_PIX_FMT_YUVJ420P:
            cvFmt = fullRange ? kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
                              : kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
            is420Planar8 = true;
            break;
        case AV_PIX_FMT_P010LE:
            cvFmt = fullRange ? kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
                              : kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
            isP010 = true;
            break;
        case AV_PIX_FMT_YUV420P10LE:
            cvFmt = fullRange ? kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
                              : kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
            is420Planar10 = true;
            break;
        case AV_PIX_FMT_YUV444P:
        case AV_PIX_FMT_YUVJ444P:
            cvFmt = fullRange ? (OSType)'444f' : (OSType)'444v';
            is444Planar8 = true;
            break;
        case AV_PIX_FMT_YUV444P10LE:
            cvFmt = fullRange ? (OSType)'xf44' : (OSType)'x444';
            is444Planar10 = true;
            break;
        case AV_PIX_FMT_BGRA:
            cvFmt = kCVPixelFormatType_32BGRA;
            isBGRA = true;
            break;
        default:
            return nullptr;
    }

    NSDictionary *attrs = @{
        (__bridge NSString *)kCVPixelBufferMetalCompatibilityKey: @YES,
        (__bridge NSString *)kCVPixelBufferIOSurfacePropertiesKey: @{}
    };
    CVPixelBufferRef pixel = nullptr;
    if (CVPixelBufferCreate(kCFAllocatorDefault, size_t(w), size_t(h), cvFmt,
                            (__bridge CFDictionaryRef)attrs, &pixel) != kCVReturnSuccess || !pixel) {
        if (is444Planar8 || is444Planar10) {
            // Fallback to BGRA if the GPU/OS refuses '444v'/'x444'.
            cvFmt = kCVPixelFormatType_32BGRA;
            if (CVPixelBufferCreate(kCFAllocatorDefault, size_t(w), size_t(h), cvFmt,
                                    (__bridge CFDictionaryRef)attrs, &pixel) != kCVReturnSuccess || !pixel) {
                return nullptr;
            }
            CVPixelBufferLockBaseAddress(pixel, 0);
            uint8_t *dst = (uint8_t *)CVPixelBufferGetBaseAddress(pixel);
            const size_t dstStride = CVPixelBufferGetBytesPerRow(pixel);
            for (int y = 0; y < h; ++y) {
                uint8_t *row = dst + size_t(y) * dstStride;
                for (int x = 0; x < w; ++x) {
                    float fy, fu, fv;
                    if (is444Planar10) {
                        const uint16_t *yp = (const uint16_t *)(frame->data[0] + size_t(y) * frame->linesize[0]);
                        const uint16_t *up = (const uint16_t *)(frame->data[1] + size_t(y) * frame->linesize[1]);
                        const uint16_t *vp = (const uint16_t *)(frame->data[2] + size_t(y) * frame->linesize[2]);
                        fy = float(yp[x]) / 1023.0f;
                        fu = float(up[x]) / 1023.0f;
                        fv = float(vp[x]) / 1023.0f;
                    } else {
                        fy = float(frame->data[0][size_t(y) * frame->linesize[0] + x]) / 255.0f;
                        fu = float(frame->data[1][size_t(y) * frame->linesize[1] + x]) / 255.0f;
                        fv = float(frame->data[2][size_t(y) * frame->linesize[2] + x]) / 255.0f;
                    }
                    if (!fullRange) {
                        fy = (fy - 16.0f / 255.0f) * (255.0f / 219.0f);
                        fu = (fu - 128.0f / 255.0f) * (255.0f / 224.0f);
                        fv = (fv - 128.0f / 255.0f) * (255.0f / 224.0f);
                    } else {
                        fu -= 0.5f;
                        fv -= 0.5f;
                    }
                    float r = fminf(1.0f, fmaxf(0.0f, fy + 1.5748f * fv));
                    float g = fminf(1.0f, fmaxf(0.0f, fy - 0.187324f * fu - 0.468124f * fv));
                    float b = fminf(1.0f, fmaxf(0.0f, fy + 1.8556f * fu));
                    row[x * 4 + 0] = uint8_t(b * 255.0f + 0.5f);
                    row[x * 4 + 1] = uint8_t(g * 255.0f + 0.5f);
                    row[x * 4 + 2] = uint8_t(r * 255.0f + 0.5f);
                    row[x * 4 + 3] = 255;
                }
            }
            CVPixelBufferUnlockBaseAddress(pixel, 0);
            return pixel;
        }
        return nullptr;
    }

    CVPixelBufferLockBaseAddress(pixel, 0);
    if (isBGRA) {
        uint8_t *dst = (uint8_t *)CVPixelBufferGetBaseAddress(pixel);
        const size_t dstStride = CVPixelBufferGetBytesPerRow(pixel);
        const size_t rowBytes = size_t(w) * 4;
        for (int y = 0; y < h; ++y) {
            memcpy(dst + size_t(y) * dstStride, frame->data[0] + size_t(y) * frame->linesize[0], rowBytes);
        }
    } else if (isNV12) {
        uint8_t *dstY = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 0);
        const size_t yStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 0);
        for (int y = 0; y < h; ++y) {
            memcpy(dstY + size_t(y) * yStride, frame->data[0] + size_t(y) * frame->linesize[0], size_t(w));
        }
        uint8_t *dstUV = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 1);
        const size_t uvStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 1);
        const int ch = (h + 1) / 2;
        const size_t cwBytes = size_t(((w + 1) / 2) * 2);
        for (int y = 0; y < ch; ++y) {
            memcpy(dstUV + size_t(y) * uvStride, frame->data[1] + size_t(y) * frame->linesize[1], cwBytes);
        }
    } else if (is420Planar8) {
        uint8_t *dstY = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 0);
        const size_t yStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 0);
        for (int y = 0; y < h; ++y) {
            memcpy(dstY + size_t(y) * yStride, frame->data[0] + size_t(y) * frame->linesize[0], size_t(w));
        }
        uint8_t *dstUV = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 1);
        const size_t uvStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 1);
        const int cw = (w + 1) / 2;
        const int ch = (h + 1) / 2;
        for (int y = 0; y < ch; ++y) {
            const uint8_t *srcU = frame->data[1] + size_t(y) * frame->linesize[1];
            const uint8_t *srcV = frame->data[2] + size_t(y) * frame->linesize[2];
            uint8_t *row = dstUV + size_t(y) * uvStride;
            for (int x = 0; x < cw; ++x) {
                row[x * 2 + 0] = srcU[x];
                row[x * 2 + 1] = srcV[x];
            }
        }
    } else if (isP010) {
        uint8_t *dstY = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 0);
        const size_t yStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 0);
        for (int y = 0; y < h; ++y) {
            memcpy(dstY + size_t(y) * yStride, frame->data[0] + size_t(y) * frame->linesize[0], size_t(w) * 2);
        }
        uint8_t *dstUV = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 1);
        const size_t uvStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 1);
        const int ch = (h + 1) / 2;
        const size_t cwBytes = size_t(((w + 1) / 2) * 4);
        for (int y = 0; y < ch; ++y) {
            memcpy(dstUV + size_t(y) * uvStride, frame->data[1] + size_t(y) * frame->linesize[1], cwBytes);
        }
    } else if (is420Planar10) {
        uint8_t *dstY = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 0);
        const size_t yStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 0);
        for (int y = 0; y < h; ++y) {
            const uint16_t *srcY = (const uint16_t *)(frame->data[0] + size_t(y) * frame->linesize[0]);
            uint16_t *row = (uint16_t *)(dstY + size_t(y) * yStride);
            for (int x = 0; x < w; ++x) row[x] = uint16_t(srcY[x] << 6);
        }
        uint8_t *dstUV = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 1);
        const size_t uvStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 1);
        const int cw = (w + 1) / 2;
        const int ch = (h + 1) / 2;
        for (int y = 0; y < ch; ++y) {
            const uint16_t *srcU = (const uint16_t *)(frame->data[1] + size_t(y) * frame->linesize[1]);
            const uint16_t *srcV = (const uint16_t *)(frame->data[2] + size_t(y) * frame->linesize[2]);
            uint16_t *row = (uint16_t *)(dstUV + size_t(y) * uvStride);
            for (int x = 0; x < cw; ++x) {
                row[x * 2 + 0] = uint16_t(srcU[x] << 6);
                row[x * 2 + 1] = uint16_t(srcV[x] << 6);
            }
        }
    } else if (is444Planar8) {
        uint8_t *dstY = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 0);
        const size_t yStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 0);
        for (int y = 0; y < h; ++y) {
            memcpy(dstY + size_t(y) * yStride, frame->data[0] + size_t(y) * frame->linesize[0], size_t(w));
        }
        uint8_t *dstUV = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 1);
        const size_t uvStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 1);
        for (int y = 0; y < h; ++y) {
            const uint8_t *srcU = frame->data[1] + size_t(y) * frame->linesize[1];
            const uint8_t *srcV = frame->data[2] + size_t(y) * frame->linesize[2];
            uint8_t *row = dstUV + size_t(y) * uvStride;
            for (int x = 0; x < w; ++x) {
                row[x * 2 + 0] = srcU[x];
                row[x * 2 + 1] = srcV[x];
            }
        }
    } else if (is444Planar10) {
        uint8_t *dstY = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 0);
        const size_t yStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 0);
        for (int y = 0; y < h; ++y) {
            const uint16_t *srcY = (const uint16_t *)(frame->data[0] + size_t(y) * frame->linesize[0]);
            uint16_t *row = (uint16_t *)(dstY + size_t(y) * yStride);
            for (int x = 0; x < w; ++x) row[x] = uint16_t(srcY[x] << 6);
        }
        uint8_t *dstUV = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pixel, 1);
        const size_t uvStride = CVPixelBufferGetBytesPerRowOfPlane(pixel, 1);
        for (int y = 0; y < h; ++y) {
            const uint16_t *srcU = (const uint16_t *)(frame->data[1] + size_t(y) * frame->linesize[1]);
            const uint16_t *srcV = (const uint16_t *)(frame->data[2] + size_t(y) * frame->linesize[2]);
            uint16_t *row = (uint16_t *)(dstUV + size_t(y) * uvStride);
            for (int x = 0; x < w; ++x) {
                row[x * 2 + 0] = uint16_t(srcU[x] << 6);
                row[x * 2 + 1] = uint16_t(srcV[x] << 6);
            }
        }
    }
    CVPixelBufferUnlockBaseAddress(pixel, 0);

    if (!isBGRA) {
        CFStringRef matrix = kCVImageBufferYCbCrMatrix_ITU_R_709_2;
        if (frame->colorspace == AVCOL_SPC_BT2020_NCL || frame->colorspace == AVCOL_SPC_BT2020_CL) {
            matrix = kCVImageBufferYCbCrMatrix_ITU_R_2020;
        } else if (frame->colorspace == AVCOL_SPC_BT470BG || frame->colorspace == AVCOL_SPC_SMPTE170M) {
            matrix = kCVImageBufferYCbCrMatrix_ITU_R_601_4;
        }
        CVBufferSetAttachment(pixel, kCVImageBufferYCbCrMatrixKey, matrix, kCVAttachmentMode_ShouldPropagate);
    }
    if (frame->color_trc == AVCOL_TRC_SMPTE2084) {
        CVBufferSetAttachment(pixel, kCVImageBufferTransferFunctionKey,
                              kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ, kCVAttachmentMode_ShouldPropagate);
    } else if (frame->color_trc == AVCOL_TRC_ARIB_STD_B67) {
        CVBufferSetAttachment(pixel, kCVImageBufferTransferFunctionKey,
                              kCVImageBufferTransferFunction_ITU_R_2100_HLG, kCVAttachmentMode_ShouldPropagate);
    }
    return pixel;
}

// Encoders repeat the sequence header at every keyframe.
static bool av1HasSequenceHeader(const uint8_t *data, size_t size) {
    for (size_t i = 0; i < size;) {
        const uint8_t head = data[i++];
        if (((head >> 3) & 15) == 1) return true;
        if (head & 4) ++i;
        if (!(head & 2)) return false;
        size_t length = 0;
        for (int shift = 0;; shift += 7) {
            if (i >= size || shift > 28) return false;
            const uint8_t byte = data[i++];
            length |= size_t(byte & 127) << shift;
            if (!(byte & 128)) break;
        }
        if (length > size - i) return false;
        i += length;
    }
    return false;
}

// Software takes over when the hardware cannot show its first keyframe, or later when three
// keyframes in a row give no picture. Until then an error only asks for a keyframe.
struct Av1Hardware {
    bool shown = false;
    int blindKeyframes = 0;
    bool failed(bool picture, bool error, bool keyframe) {
        if (picture) {
            shown = true;
            blindKeyframes = 0;
            return false;
        }
        if (!keyframe) return false;
        ++blindKeyframes;
        return (!shown && error) || blindKeyframes >= 3;
    }
};

static void decodeRawAv1(MTKView *view) {
    // FFmpeg's own decoder only works with VideoToolbox, libdav1d only in software.
    const AVCodec *native = avcodec_find_decoder_by_name("av1");
    const AVCodec *software = avcodec_find_decoder_by_name("libdav1d");
    if (!software) software = avcodec_find_decoder(AV_CODEC_ID_AV1);
    AVBufferRef *device = nullptr;
    AVCodecContext *codec = nullptr;
    AVFrame *frame = av_frame_alloc();
    AVPacket *packet = av_packet_alloc();
    activeCodecId.store(AV_CODEC_ID_AV1, std::memory_order_relaxed);
    bool loggedSwAv1 = false;
    int result = [&]() -> int {
        if (!frame || !packet) return 1;
        auto openCodec = [&](bool hardware) -> bool {
            avcodec_free_context(&codec);
            av_buffer_unref(&device);
            const AVCodec *decoder = hardware ? native : software;
            if (!decoder) return false;
            codec = avcodec_alloc_context3(decoder);
            if (!codec) return false;
            codec->flags |= AV_CODEC_FLAG_LOW_DELAY;
            codec->max_pixels = 8192LL * 4320;
            if (hardware) {
                if (av_hwdevice_ctx_create(&device, AV_HWDEVICE_TYPE_VIDEOTOOLBOX, nullptr, nullptr, 0) < 0) return false;
                codec->get_format = selectFormat;
                codec->hw_device_ctx = av_buffer_ref(device);
                codec->thread_count = 1;
                return codec->hw_device_ctx && avcodec_open2(codec, decoder, nullptr) >= 0;
            }
            // Threads work inside one frame, so they add no frame of delay.
            codec->thread_count = 0;
            av_opt_set_int(codec->priv_data, "max_frame_delay", 1, 0);
            if (avcodec_open2(codec, decoder, nullptr) < 0) return false;
            if (!loggedSwAv1) {
                loggedSwAv1 = true;
                fprintf(stderr, "av1_decode=software\n");
                fflush(stderr);
            }
            return true;
        };
        bool usingHw = VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1) && openCodec(true);
        if (!usingHw && !openCodec(false)) return 8;
        Av1Hardware hardware;
        int64_t seq = 0;
        bool picture = false, error = false;
        // False when the window is closing.
        auto decodePacket = [&]() -> bool {
            picture = error = false;
            const CFTimeInterval decStart = CACurrentMediaTime();
            int rc = avcodec_send_packet(codec, packet);
            while (rc >= 0 && (rc = avcodec_receive_frame(codec, frame)) >= 0) {
                if (usingHw && frame->format != AV_PIX_FMT_VIDEOTOOLBOX) {
                    error = true;
                    av_frame_unref(frame);
                    continue;
                }
                CVPixelBufferRef pixel = cvPixelBufferFromAvFrame(frame);
                if (!pixel) { av_frame_unref(frame); continue; }
                picture = true;
                const CFTimeInterval decEnd = CACurrentMediaTime();
                const uint32_t us = (uint32_t)fmin(500000.0, fmax(0.0, (decEnd - decStart) * 1e6));
                const uint32_t prevUs = decodeUsEma.load(std::memory_order_relaxed);
                decodeUsEma.store(prevUs ? (prevUs * 7 + us * 3) / 10 : us, std::memory_order_relaxed);
                gStageStats.recordDecode(double(us) / 1000.0, decEnd);
                const bool hdr = frame->color_trc == AVCOL_TRC_SMPTE2084 || frame->color_trc == AVCOL_TRC_ARIB_STD_B67;
                activeHdr.store(hdr, std::memory_order_relaxed);
                av_frame_unref(frame);
                if (!enqueueFrame(pixel)) return false;
                requestDraw(view);
            }
            if (rc != AVERROR(EAGAIN) && rc != AVERROR_EOF) error = true;
            return true;
        };
        for (;;) {
            uint32_t frameLen = 0;
            if (!readExactFd(STDIN_FILENO, &frameLen, 4)) return 0;
            if (!frameLen || frameLen > 8388608) return 9;
            if (av_new_packet(packet, (int)frameLen) < 0) return 10;
            if (!readExactFd(STDIN_FILENO, packet->data, frameLen)) { av_packet_unref(packet); return 0; }
            streamBytes.fetch_add(frameLen, std::memory_order_relaxed);
            rxPacketCount.fetch_add(1, std::memory_order_relaxed);
            packet->pts = ++seq;
            const bool keyframe = av1HasSequenceHeader(packet->data, frameLen);
            if (!decodePacket()) return 0;
            if (error) {
                decodeErrorCount.fetch_add(1, std::memory_order_relaxed);
                requestIdrFromHost();
            }
            if (usingHw && hardware.failed(picture, error, keyframe)) {
                usingHw = false;
                if (!openCodec(false)) return 8;
                requestIdrFromHost();
                if (!decodePacket()) return 0;
            }
            av_packet_unref(packet);
        }
    }();
    av_packet_free(&packet); av_frame_free(&frame);
    avcodec_free_context(&codec); av_buffer_unref(&device);
    failure = result; done = true;
    requestDraw(view);
}

static void decodeRaw(MTKView *view) {
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    uint8_t codecId = 0;
    if (!readExactFd(STDIN_FILENO, &codecId, 1) || codecId < 1 || codecId > 3) {
        failure = 5; done = true; requestDraw(view); return;
    }
    if (codecId == 3) { decodeRawAv1(view); return; }
    const char *codecLabel = (codecId == 2) ? "HEVC" : "H264";
    activeCodecId.store(codecId == 2 ? AV_CODEC_ID_HEVC : AV_CODEC_ID_H264, std::memory_order_relaxed);

    CMVideoFormatDescriptionRef formatDesc = nullptr;
    VTDecompressionSessionRef session = nullptr;
    AVCodecContext *swCodec = nullptr;
    AVFrame *swFrame = nullptr;
    AVPacket *swPacket = nullptr;
    bool useSoftware = false;
    bool swSeededPs = false;
    int vtSessionFailures = 0;
    std::vector<std::vector<uint8_t>> paramSets;
    std::vector<uint8_t> frameBuf;
    std::vector<AnnexBNal> nalusBuf;
    std::atomic_bool stopLoop{false};
    std::atomic_bool needRebuild{false};
    std::atomic_bool vtDecodedAny{false};
    std::atomic_int consecutiveErrs{0};
    __block bool loggedErr = false;

    auto tearDownVt = [&]() {
        if (session) {
            VTDecompressionSessionWaitForAsynchronousFrames(session);
            VTDecompressionSessionInvalidate(session);
            CFRelease(session);
            session = nullptr;
        }
        if (formatDesc) { CFRelease(formatDesc); formatDesc = nullptr; }
    };

    auto tearDownSw = [&]() {
        av_packet_free(&swPacket);
        av_frame_free(&swFrame);
        avcodec_free_context(&swCodec);
    };

    auto activateSoftwareFallback = [&](const char *reason) -> bool {
        if (useSoftware && swCodec) return true;
        tearDownVt();
        const AVCodec *dec = avcodec_find_decoder(codecId == 2 ? AV_CODEC_ID_HEVC : AV_CODEC_ID_H264);
        if (!dec) return false;
        swCodec = avcodec_alloc_context3(dec);
        swFrame = av_frame_alloc();
        swPacket = av_packet_alloc();
        if (!swCodec || !swFrame || !swPacket) { tearDownSw(); return false; }
        swCodec->thread_count = 4;
        swCodec->flags |= AV_CODEC_FLAG_LOW_DELAY;
        swCodec->max_pixels = 8192LL * 4320;
        if (avcodec_open2(swCodec, dec, nullptr) < 0) { tearDownSw(); return false; }
        useSoftware = true;
        swSeededPs = false;
        fprintf(stderr, "vt_fallback=software codec=%s reason=%s\n", codecLabel, reason);
        fflush(stderr);
        requestIdrFromHost();
        return true;
    };

    auto decodeSoftwareFrame = [&](const uint8_t *data, size_t len, int64_t pts) -> bool {
        if (!swCodec || !swFrame || !swPacket) return false;
        std::vector<uint8_t> combined;
        const uint8_t *sendPtr = data;
        size_t sendLen = len;
        if (!swSeededPs && !paramSets.empty()) {
            static const uint8_t sc[4] = {0, 0, 0, 1};
            for (const auto &ps : paramSets) {
                if (!ps.empty()) {
                    combined.insert(combined.end(), sc, sc + 4);
                    combined.insert(combined.end(), ps.begin(), ps.end());
                }
            }
            if (!combined.empty()) {
                combined.insert(combined.end(), data, data + len);
                sendPtr = combined.data();
                sendLen = combined.size();
            }
            swSeededPs = true;
        }
        if (av_new_packet(swPacket, (int)sendLen) < 0) return false;
        memcpy(swPacket->data, sendPtr, sendLen);
        swPacket->pts = pts;
        const CFTimeInterval decStart = CACurrentMediaTime();
        int rc = avcodec_send_packet(swCodec, swPacket);
        av_packet_unref(swPacket);
        if (rc < 0) {
            decodeErrorCount.fetch_add(1, std::memory_order_relaxed);
            return true;
        }
        while ((rc = avcodec_receive_frame(swCodec, swFrame)) >= 0) {
            CVPixelBufferRef pixel = cvPixelBufferFromAvFrame(swFrame);
            if (!pixel) { av_frame_unref(swFrame); continue; }
            const CFTimeInterval decEnd = CACurrentMediaTime();
            const uint32_t us = (uint32_t)fmin(500000.0, fmax(0.0, (decEnd - decStart) * 1e6));
            const uint32_t prevUs = decodeUsEma.load(std::memory_order_relaxed);
            decodeUsEma.store(prevUs ? (prevUs * 7 + us * 3) / 10 : us, std::memory_order_relaxed);
            gStageStats.recordDecode(double(us) / 1000.0, decEnd);
            const bool hdr = swFrame->color_trc == AVCOL_TRC_SMPTE2084 || swFrame->color_trc == AVCOL_TRC_ARIB_STD_B67;
            activeHdr.store(hdr, std::memory_order_relaxed);
            av_frame_unref(swFrame);
            if (!enqueueFrame(pixel)) return false;
            requestDraw(view);
        }
        return true;
    };

    auto rebuildSession = [&]() -> bool {
        size_t needed = (codecId == 2) ? 3 : 2;
        if (paramSets.size() < needed) return false;
        for (size_t i = 0; i < needed; ++i) if (paramSets[i].empty()) return false;
        tearDownVt();
        std::vector<const uint8_t *> ptrs(needed);
        std::vector<size_t> sizes(needed);
        for (size_t i = 0; i < needed; ++i) {
            ptrs[i] = paramSets[i].data();
            sizes[i] = paramSets[i].size();
        }
        OSStatus st = (codecId == 2)
            ? CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                kCFAllocatorDefault, needed, ptrs.data(), sizes.data(), 4, nullptr, &formatDesc)
            : CMVideoFormatDescriptionCreateFromH264ParameterSets(
                kCFAllocatorDefault, needed, ptrs.data(), sizes.data(), 4, &formatDesc);
        if (st != noErr || !formatDesc) {
            fprintf(stderr, "VT formatDesc failed status=%d\n", (int)st);
            fflush(stderr);
            ++vtSessionFailures;
            return false;
        }
        NSDictionary *decoderSpec = @{
            (__bridge NSString *)kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder: @YES
        };
        NSDictionary *imageAttrs = @{
            (__bridge NSString *)kCVPixelBufferMetalCompatibilityKey: @YES,
            (__bridge NSString *)kCVPixelBufferIOSurfacePropertiesKey: @{}
        };
        st = VTDecompressionSessionCreate(kCFAllocatorDefault, formatDesc,
            (__bridge CFDictionaryRef)decoderSpec, (__bridge CFDictionaryRef)imageAttrs,
            nullptr, &session);
        if (st != noErr || !session) {
            // Retry requesting explicit BGRA output in case native YUV pixel format is unsupported (e.g. 4:4:4).
            NSDictionary *bgraAttrs = @{
                (__bridge NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
                (__bridge NSString *)kCVPixelBufferMetalCompatibilityKey: @YES,
                (__bridge NSString *)kCVPixelBufferIOSurfacePropertiesKey: @{}
            };
            st = VTDecompressionSessionCreate(kCFAllocatorDefault, formatDesc,
                nullptr, (__bridge CFDictionaryRef)bgraAttrs,
                nullptr, &session);
        }
        if (st != noErr || !session) {
            fprintf(stderr, "VTDecompressionSessionCreate failed status=%d\n", (int)st);
            fflush(stderr);
            ++vtSessionFailures;
            return false;
        }
        vtSessionFailures = 0;
        VTSessionSetProperty(session, kVTDecompressionPropertyKey_RealTime, kCFBooleanTrue);
        VTSessionSetProperty(session, kVTDecompressionPropertyKey_MaximizePowerEfficiency, kCFBooleanFalse);
        fprintf(stderr, "direct_vt=1 codec=%s\n", codecLabel);
        fflush(stderr);
        return true;
    };

    int64_t ptsSeq = 0;
    for (;;) {
        uint32_t frameLen = 0;
        if (!readExactFd(STDIN_FILENO, &frameLen, 4)) break;
        if (!frameLen || frameLen > 8388608) { failure = 9; break; }
        frameBuf.resize(frameLen);
        if (!readExactFd(STDIN_FILENO, frameBuf.data(), frameLen)) break;
        streamBytes.fetch_add(frameLen, std::memory_order_relaxed);
        rxPacketCount.fetch_add(1, std::memory_order_relaxed);

        if (useSoftware) {
            if (!decodeSoftwareFrame(frameBuf.data(), frameLen, ++ptsSeq)) break;
            continue;
        }

        if (needRebuild.exchange(false, std::memory_order_acq_rel)) {
            if (!vtDecodedAny.load(std::memory_order_acquire)
                && consecutiveErrs.load(std::memory_order_relaxed) >= 3) {
                if (activateSoftwareFallback("decode_errors")) {
                    if (!decodeSoftwareFrame(frameBuf.data(), frameLen, ++ptsSeq)) break;
                    continue;
                }
            }
            fprintf(stderr, "VT session rebuild requested\n");
            fflush(stderr);
            rebuildSession();
            requestIdrFromHost();
        }

        std::vector<uint8_t> *avccPtr = gAvccPool.acquire();
        bool psChanged = false;
        if (!buildAvccFrame(codecId, frameBuf.data(), frameLen, paramSets, psChanged, *avccPtr, nalusBuf)) {
            gAvccPool.release(avccPtr);
            continue;
        }
        if (psChanged || !session) {
            if (!rebuildSession()) {
                gAvccPool.release(avccPtr);
                if (vtSessionFailures >= 1 && activateSoftwareFallback("session_create_failed")) {
                    if (!decodeSoftwareFrame(frameBuf.data(), frameLen, ++ptsSeq)) break;
                }
                continue;
            }
        }
        if (avccPtr->empty() || !session) { gAvccPool.release(avccPtr); continue; }

        CMBlockBufferCustomBlockSource src{};
        src.version = kCMBlockBufferCustomBlockSourceVersion;
        src.FreeBlock = releaseAvccBlock;
        src.refCon = avccPtr;
        CMBlockBufferRef blockBuf = nullptr;
        const size_t sampleSize = avccPtr->size();
        OSStatus st = CMBlockBufferCreateWithMemoryBlock(kCFAllocatorDefault,
            avccPtr->data(), sampleSize, nullptr, &src,
            0, sampleSize, 0, &blockBuf);
        if (st != noErr || !blockBuf) { gAvccPool.release(avccPtr); continue; }

        CMSampleBufferRef sampleBuf = nullptr;
        CMSampleTimingInfo timing{};
        timing.presentationTimeStamp = CMTimeMake(++ptsSeq, 60);
        timing.decodeTimeStamp = kCMTimeInvalid;
        timing.duration = kCMTimeInvalid;
        st = CMSampleBufferCreateReady(kCFAllocatorDefault, blockBuf, formatDesc,
            1, 1, &timing, 1, &sampleSize, &sampleBuf);
        CFRelease(blockBuf);
        if (st != noErr || !sampleBuf) continue;

        const CFTimeInterval decStart = CACurrentMediaTime();
        VTDecodeInfoFlags infoFlags = 0;
        std::atomic_bool *stopPtr = &stopLoop;
        std::atomic_bool *rebuildPtr = &needRebuild;
        std::atomic_bool *decodedAnyPtr = &vtDecodedAny;
        std::atomic_int *errsPtr = &consecutiveErrs;
        st = VTDecompressionSessionDecodeFrameWithOutputHandler(session, sampleBuf,
            kVTDecodeFrame_EnableAsynchronousDecompression, &infoFlags,
            ^(OSStatus status, VTDecodeInfoFlags, CVImageBufferRef img, CMTime, CMTime) {
                if (status != noErr || !img) {
                    decodeErrorCount.fetch_add(1, std::memory_order_relaxed);
                    const int errs = errsPtr->fetch_add(1, std::memory_order_relaxed) + 1;
                    if (!loggedErr) {
                        fprintf(stderr, "VT decode transient status=%d errs=%d\n", (int)status, errs);
                        fflush(stderr);
                        loggedErr = true;
                    }
                    const bool hwProven = decodedAnyPtr->load(std::memory_order_acquire);
                    const bool sessionBroken =
                        (status == kVTInvalidSessionErr || status == kVTVideoDecoderMalfunctionErr);
                    if (sessionBroken) {
                        rebuildPtr->store(true, std::memory_order_release);
                        requestIdrFromHost();
                    } else if (errs >= (hwProven ? 6 : 3)) {
                        // Once HW VideoToolbox has decoded cleanly, transient -12909 (bad data /
                        // missing reference after packet loss) must NOT drop us to CPU software decode.
                        if (!hwProven) {
                            rebuildPtr->store(true, std::memory_order_release);
                        }
                        requestIdrFromHost();
                    }
                    return;
                }
                loggedErr = false;
                decodedAnyPtr->store(true, std::memory_order_release);
                errsPtr->store(0, std::memory_order_relaxed);
                const CFTimeInterval decEnd = CACurrentMediaTime();
                const uint32_t us = (uint32_t)fmin(500000.0, fmax(0.0, (decEnd - decStart) * 1e6));
                const uint32_t prevUs = decodeUsEma.load(std::memory_order_relaxed);
                decodeUsEma.store(prevUs ? (prevUs * 7 + us * 3) / 10 : us, std::memory_order_relaxed);
                gStageStats.recordDecode(double(us) / 1000.0, decEnd);
                CVPixelBufferRef pixel = CVPixelBufferRetain((CVPixelBufferRef)img);
                CFTypeRef trc = CVBufferCopyAttachment(pixel, kCVImageBufferTransferFunctionKey, nullptr);
                bool hdr = false;
                if (trc) {
                    hdr = CFEqual(trc, kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ) ||
                          CFEqual(trc, kCVImageBufferTransferFunction_ITU_R_2100_HLG);
                    CFRelease(trc);
                }
                activeHdr.store(hdr, std::memory_order_relaxed);
                if (!enqueueFrame(pixel)) { stopPtr->store(true, std::memory_order_release); return; }
                requestDraw(view);
            });
        CFRelease(sampleBuf);
        if (st != noErr) {
            decodeErrorCount.fetch_add(1, std::memory_order_relaxed);
            const int errs = consecutiveErrs.fetch_add(1, std::memory_order_relaxed) + 1;
            if (!loggedErr) {
                fprintf(stderr, "VT submit transient status=%d errs=%d\n", (int)st, errs);
                fflush(stderr);
                loggedErr = true;
            }
            const bool hwProven = vtDecodedAny.load(std::memory_order_acquire);
            const bool sessionBroken =
                (st == kVTInvalidSessionErr || st == kVTVideoDecoderMalfunctionErr);
            if (sessionBroken) {
                needRebuild.store(true, std::memory_order_release);
                requestIdrFromHost();
            } else if (errs >= (hwProven ? 6 : 3)) {
                if (!hwProven) {
                    needRebuild.store(true, std::memory_order_release);
                }
                requestIdrFromHost();
            }
        }
        if (stopLoop.load(std::memory_order_acquire)) break;
    }
    tearDownVt();
    tearDownSw();
    done = true;
    requestDraw(view);
}

static const char *overlayCodecName(int id);

static void decode(bool mkv, MTKView *view) {
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    const bool reportFormat = enabledFlag("STREAM_VIDEO_FORMATS");
    OSType lastFormat = 0;
    size_t lastWidth = 0, lastHeight = 0;
    AVFormatContext *container = nullptr;
    AVCodecContext *codec = nullptr;
    AVBufferRef *device = nullptr;
    AVFrame *frame = av_frame_alloc();
    AVPacket *packet = av_packet_alloc();
    AVDictionary *opts = nullptr;
    av_dict_set(&opts, "protocol_whitelist", "pipe", 0);
    av_dict_set(&opts, "probesize", "65536", 0);
    av_dict_set(&opts, "analyzeduration", "100000", 0);
    int result = [&]() -> int {
        if (!packet || !frame) return 1;
        if (avformat_open_input(&container, "pipe:0", av_find_input_format(mkv ? "matroska" : "mpegts"), &opts) < 0) return 2;
        const AVCodec *decoder = nullptr;
        int video = av_find_best_stream(container, AVMEDIA_TYPE_VIDEO, -1, -1, &decoder, 0);
        if (video < 0 || !decoder) {
            if (avformat_find_stream_info(container, nullptr) < 0) return 3;
            video = av_find_best_stream(container, AVMEDIA_TYPE_VIDEO, -1, -1, &decoder, 0);
            if (video < 0 || !decoder) return 4;
        }
        auto params = container->streams[video]->codecpar;
        if (params->codec_id != AV_CODEC_ID_H264 && params->codec_id != AV_CODEC_ID_HEVC && params->codec_id != AV_CODEC_ID_AV1) return 5;
        activeCodecId.store(params->codec_id, std::memory_order_relaxed);
        if (av_hwdevice_ctx_create(&device, AV_HWDEVICE_TYPE_VIDEOTOOLBOX, nullptr, nullptr, 0) < 0) {
            device = nullptr;
        }
        codec = avcodec_alloc_context3(decoder);
        if (!codec || avcodec_parameters_to_context(codec, params) < 0) return 7;
        if (device) {
            codec->get_format = selectFormat;
            codec->hw_device_ctx = av_buffer_ref(device);
            codec->thread_count = 1;
        } else {
            codec->thread_count = 4;
            fprintf(stderr, "vt_fallback=software codec=%s\n", overlayCodecName(params->codec_id));
            fflush(stderr);
        }
        codec->flags |= AV_CODEC_FLAG_LOW_DELAY;
        codec->max_pixels = 8192LL * 4320;
        if (avcodec_open2(codec, decoder, nullptr) < 0) return 8;
        bool loggedSw = (device == nullptr);
        for (;;) {
            const int status = av_read_frame(container, packet);
            if (status < 0 && status != AVERROR_EOF) return 9;
            if (status >= 0 && packet->stream_index != video) { av_packet_unref(packet); continue; }
            if (status >= 0 && packet->size > 0) {
                streamBytes.fetch_add(uint64_t(packet->size), std::memory_order_relaxed);
                rxPacketCount.fetch_add(1, std::memory_order_relaxed);
            }
            const CFTimeInterval decStart = CACurrentMediaTime();
            int rc = avcodec_send_packet(codec, status < 0 ? nullptr : packet);
            av_packet_unref(packet);
            if (rc < 0) return 10;
            while ((rc = avcodec_receive_frame(codec, frame)) >= 0) {
                if (frame->format != AV_PIX_FMT_VIDEOTOOLBOX && !loggedSw) {
                    loggedSw = true;
                    fprintf(stderr, "vt_fallback=software codec=%s\n", overlayCodecName(params->codec_id));
                    fflush(stderr);
                }
                CVPixelBufferRef pixel = cvPixelBufferFromAvFrame(frame);
                if (!pixel) return 11;
                const CFTimeInterval decEnd = CACurrentMediaTime();
                const uint32_t us = (uint32_t)fmin(500000.0, fmax(0.0, (decEnd - decStart) * 1e6));
                const uint32_t prevUs = decodeUsEma.load(std::memory_order_relaxed);
                decodeUsEma.store(prevUs ? (prevUs * 7 + us * 3) / 10 : us, std::memory_order_relaxed);
                gStageStats.recordDecode(double(us) / 1000.0, decEnd);
                const bool hdr = frame->color_trc == AVCOL_TRC_SMPTE2084 || frame->color_trc == AVCOL_TRC_ARIB_STD_B67;
                activeHdr.store(hdr, std::memory_order_relaxed);
                if (hdr && !CVBufferHasAttachment(pixel, kCVImageBufferTransferFunctionKey)) {
                    CVBufferSetAttachment(pixel, kCVImageBufferTransferFunctionKey,
                        frame->color_trc == AVCOL_TRC_SMPTE2084 ? kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ : kCVImageBufferTransferFunction_ITU_R_2100_HLG, kCVAttachmentMode_ShouldPropagate);
                }
                if (reportFormat) {
                    const OSType format = CVPixelBufferGetPixelFormatType(pixel);
                    const size_t width = CVPixelBufferGetWidth(pixel), height = CVPixelBufferGetHeight(pixel);
                    if (format != lastFormat || width != lastWidth || height != lastHeight) {
                        const bool chroma = CVPixelBufferGetPlaneCount(pixel) > 1;
                        fprintf(stderr, "Metal surface=%08x size=%zux%zu chroma=%zux%zu\n",
                            unsigned(format), width, height,
                            chroma ? CVPixelBufferGetWidthOfPlane(pixel, 1) : size_t(0),
                            chroma ? CVPixelBufferGetHeightOfPlane(pixel, 1) : size_t(0));
                        lastFormat = format; lastWidth = width; lastHeight = height;
                    }
                }
                av_frame_unref(frame);
                if (!enqueueFrame(pixel)) return 0;
                requestDraw(view);
            }
            if (rc != AVERROR(EAGAIN) && rc != AVERROR_EOF) return 13;
            if (status < 0) return 0;
        }
    }();
    av_dict_free(&opts); av_packet_free(&packet); av_frame_free(&frame);
    avcodec_free_context(&codec); av_buffer_unref(&device); avformat_close_input(&container);
    failure = result; done = true;
    requestDraw(view);
}

struct ShaderUniforms {
    float rectMin[2];
    float rectSize[2];
    float texSize[2];
    float uvMin[2];
    float uvSize[2];
    uint32_t fullRange;
    uint32_t isBT2020;
    uint32_t isHDR;
    uint32_t isBT601;
    uint32_t isEDR;
    uint32_t _pad;
};

static const char *kMetalShaders = R"MSL(
#include <metal_stdlib>
using namespace metal;

struct VertexOut {
    float4 pos [[position]];
    float2 uv;
};

struct Uniforms {
    float2 rectMin;
    float2 rectSize;
    float2 texSize;
    float2 uvMin;
    float2 uvSize;
    uint fullRange;
    uint isBT2020;
    uint isHDR;
    uint isBT601;
    uint isEDR;
    uint _pad;
};

vertex VertexOut vsQuad(uint id [[vertex_id]], constant Uniforms &u [[buffer(0)]]) {
    float2 corner = float2(id & 1, (id >> 1) & 1);
    float2 p = u.rectMin + corner * u.rectSize;
    VertexOut out;
    out.pos = float4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    out.uv = u.uvMin + corner * u.uvSize;
    return out;
}

static inline float3 pqToLinear(float3 pq) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = 2523.0 / 4096.0 * 128.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = 2413.0 / 4096.0 * 32.0;
    const float c3 = 2392.0 / 4096.0 * 32.0;
    float3 p = pow(max(pq, 0.0), 1.0 / m2);
    float3 num = max(p - c1, 0.0);
    float3 den = max(c2 - c3 * p, 1e-6);
    return pow(num / den, 1.0 / m1) * 100.0;
}

static inline float3 srgbToLinear(float3 c) {
    c = clamp(c, 0.0, 1.0);
    float3 lo = c / 12.92;
    float3 hi = pow((c + 0.055) / 1.055, 2.4);
    return select(hi, lo, c <= 0.04045);
}

static inline float3 linearToSrgb(float3 c) {
    c = clamp(c, 0.0, 1.0);
    float3 lo = c * 12.92;
    float3 hi = 1.055 * pow(c, 1.0 / 2.4) - 0.055;
    return select(hi, lo, c <= 0.0031308);
}

static inline float3 yuvToRgb(float y, float u, float v, constant Uniforms &uni) {
    if (uni.fullRange == 0) {
        y = (y - 16.0 / 255.0) * (255.0 / 219.0);
        u = (u - 128.0 / 255.0) * (255.0 / 224.0);
        v = (v - 128.0 / 255.0) * (255.0 / 224.0);
    } else {
        u = u - 0.5;
        v = v - 0.5;
    }
    float3 rgb;
    if (uni.isBT2020 != 0) {
        rgb.r = y + 1.4746 * v;
        rgb.g = y - 0.16455 * u - 0.57135 * v;
        rgb.b = y + 1.8814 * u;
    } else if (uni.isBT601 != 0) {
        rgb.r = y + 1.402 * v;
        rgb.g = y - 0.344136 * u - 0.714136 * v;
        rgb.b = y + 1.772 * u;
    } else {
        rgb.r = y + 1.5748 * v;
        rgb.g = y - 0.187324 * u - 0.468124 * v;
        rgb.b = y + 1.8556 * u;
    }
    if (uni.isHDR != 0) {
        float3 lin = pqToLinear(clamp(rgb, 0.0, 1.0));
        if (uni.isEDR != 0) {
            return clamp(lin, 0.0, 16.0);
        }
        lin = lin / (1.0 + lin);
        return linearToSrgb(lin);
    }
    rgb = clamp(rgb, 0.0, 1.0);
    return (uni.isEDR != 0) ? srgbToLinear(rgb) : rgb;
}

fragment float4 fragBGRA(VertexOut in [[stage_in]],
                        texture2d<float> tex [[texture(0)]],
                        constant Uniforms &uni [[buffer(0)]]) {
    constexpr sampler s(filter::linear, address::clamp_to_edge);
    float3 rgb = clamp(tex.sample(s, in.uv).rgb, 0.0, 1.0);
    return float4((uni.isEDR != 0) ? srgbToLinear(rgb) : rgb, 1.0);
}

fragment float4 fragNV12(VertexOut in [[stage_in]],
                        texture2d<float> yTex [[texture(0)]],
                        texture2d<float> uvTex [[texture(1)]],
                        constant Uniforms &uni [[buffer(0)]]) {
    constexpr sampler s(filter::linear, address::clamp_to_edge);
    float y = yTex.sample(s, in.uv).r;
    float2 uv = uvTex.sample(s, in.uv).rg;
    return float4(yuvToRgb(y, uv.r, uv.g, uni), 1.0);
}

fragment float4 fragP010(VertexOut in [[stage_in]],
                        texture2d<float> yTex [[texture(0)]],
                        texture2d<float> uvTex [[texture(1)]],
                        constant Uniforms &uni [[buffer(0)]]) {
    constexpr sampler s(filter::linear, address::clamp_to_edge);
    float y = yTex.sample(s, in.uv).r;
    float2 uv = uvTex.sample(s, in.uv).rg;
    return float4(yuvToRgb(y, uv.r, uv.g, uni), 1.0);
}

fragment float4 fragPlanar3(VertexOut in [[stage_in]],
                            texture2d<float> yTex [[texture(0)]],
                            texture2d<float> uTex [[texture(1)]],
                            texture2d<float> vTex [[texture(2)]],
                            constant Uniforms &uni [[buffer(0)]]) {
    constexpr sampler s(filter::linear, address::clamp_to_edge);
    float y = yTex.sample(s, in.uv).r;
    float u = uTex.sample(s, in.uv).r;
    float v = vTex.sample(s, in.uv).r;
    return float4(yuvToRgb(y, u, v, uni), 1.0);
}
)MSL";

// SDR video is sRGB. STREAM_COLORSPACE=display shows it in the colors of the screen instead.
static CGColorSpaceRef sdrLayerColorSpace() {
    static CGColorSpaceRef space = [] {
        const char *value = getenv("STREAM_COLORSPACE");
        return value && !strcmp(value, "display") ? nullptr : CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    }();
    return space;
}

@interface Renderer : NSObject<MTKViewDelegate, NSWindowDelegate>
@property(strong) CIImage *lastImage;
@property BOOL needsRedraw;
@property(strong) CIContext *context;
@property(strong) id<MTLCommandQueue> queue;
@property(strong) id<MTLRenderPipelineState> pipeBGRA;
@property(strong) id<MTLRenderPipelineState> pipeNV12;
@property(strong) id<MTLRenderPipelineState> pipeP010;
@property(strong) id<MTLRenderPipelineState> pipePlanar3;
@property(assign) CVMetalTextureCacheRef texCache;
@property(assign) CVPixelBufferRef lastPixel;
@property(assign) MTLPixelFormat pipeFormat;
@property(assign) uint32_t renderCount;
-(void)clearLastFrame;
-(void)ensurePipelines:(MTLPixelFormat)fmt;
@end

@implementation Renderer
-(void)dealloc {
    [self clearLastFrame];
    if (_texCache) { CFRelease(_texCache); _texCache = nullptr; }
}
-(void)clearLastFrame {
    if (_lastPixel) { CVPixelBufferRelease(_lastPixel); _lastPixel = nullptr; }
    self.lastImage = nil;
}
-(void)ensurePipelines:(MTLPixelFormat)fmt {
    if (_pipeBGRA && _pipeFormat == fmt) return;
    id<MTLDevice> dev = self.queue.device;
    if (!_texCache) {
        CVMetalTextureCacheCreate(kCFAllocatorDefault, nullptr, dev, nullptr, &_texCache);
    }
    NSError *err = nil;
    id<MTLLibrary> lib = [dev newLibraryWithSource:@(kMetalShaders) options:nil error:&err];
    if (!lib) {
        fprintf(stderr, "Metal shader compile failed: %s\n", err.localizedDescription.UTF8String);
        return;
    }
    id<MTLFunction> vs = [lib newFunctionWithName:@"vsQuad"];
    auto makePipe = [&](NSString *fragName) -> id<MTLRenderPipelineState> {
        MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
        d.vertexFunction = vs;
        d.fragmentFunction = [lib newFunctionWithName:fragName];
        d.colorAttachments[0].pixelFormat = fmt;
        return [dev newRenderPipelineStateWithDescriptor:d error:nil];
    };
    _pipeBGRA = makePipe(@"fragBGRA");
    _pipeNV12 = makePipe(@"fragNV12");
    _pipeP010 = makePipe(@"fragP010");
    _pipePlanar3 = makePipe(@"fragPlanar3");
    _pipeFormat = fmt;
}
-(NSApplicationPresentationOptions)window:(NSWindow *)window willUseFullScreenPresentationOptions:(NSApplicationPresentationOptions)proposedOptions {
    (void)proposedOptions;
    return resolvePresentationOptions(
        true, true, desktopInput && !paused && shouldCaptureSysShortcuts(window), true);
}
-(void)windowDidBecomeKey:(NSNotification *)notification {
    if (gFullscreenTransition) return;
    NSWindow *w = notification.object;
    StreamMetalView *v = gStreamView;
    if (mouse && !paused && w && v) {
        NSPoint pt = [v convertPoint:w.mouseLocationOutsideOfEventStream fromView:nil];
        if (!NSPointInRect(pt, v.bounds) && NSEvent.pressedMouseButtons != 0) {
            pendingNonClientActivate = true;
        } else {
            pendingNonClientActivate = false;
        }
    }
    syncMouseCaptureForWindow(w);
    syncSysKeyTap(w);
    if (desktopInput) { padsInput(NSApp.active && !paused); inputTitle(w); }
    syncCapsLock();
    handleCursorStateChanged();
}
-(void)windowDidResignKey:(NSNotification *)notification {
    if (gFullscreenTransition) return;
    pendingNonClientActivate = false;
    keys = 0;
    if (pad) { extraInput(nil, nullptr, false); simplePad(nil, nullptr); }
    if (desktopInput) { resetDesktop(); padsInput(false); inputTitle(notification.object); }
    else setMouseCapturedState(false);
    syncSysKeyTap(notification.object);
    handleCursorStateChanged();
}
-(void)windowWillStartLiveResize:(NSNotification *)notification {
    (void)notification;
    inLiveResize = true;
    setMouseCapturedState(false);
}
-(void)windowDidEndLiveResize:(NSNotification *)notification {
    inLiveResize = false;
    fitWindowToVideo(notification.object);
    rememberWindow(notification.object);
    pendingNonClientActivate = true;
    syncMouseCaptureForWindow(notification.object);
}
-(void)windowDidMove:(NSNotification *)notification {
    if (mouseCaptured) syncMouseCaptureForWindow(notification.object);
    rememberWindow(notification.object);
}
-(void)windowDidMiniaturize:(NSNotification *)notification {
    (void)notification;
    keepDisplayAwake(false);
    setMouseCapturedState(false);
}
-(void)windowDidDeminiaturize:(NSNotification *)notification {
    keepDisplayAwake(true);
    syncMouseCaptureForWindow(notification.object);
}
-(void)windowWillClose:(NSNotification *)notification {
    (void)notification;
    syncScrollTap(true);
    setMouseCapturedState(false);
    teardownSysKeyTap();
    closeFrames();
    if (gRenderThread.joinable()) gRenderThread.join();
    gStageStats.printSummary();
    [self clearLastFrame];
    if (desktopInput) { resetDesktop(); padsInput(false); }
    stopMotion();
    stopAsyncInputWriter();
    [NSApp terminate:nil];
}
-(void)mtkView:(MTKView *)view drawableSizeWillChange:(CGSize)size {
    if (size.width > 0 && size.height > 0) {
        if (view.window) refreshTopInset(view.window);
        self.needsRedraw = YES;
        renderNeedsRedraw.store(true, std::memory_order_release);
        if (mouseCaptured && view.window) syncMouseCaptureForWindow(view.window);
        else handleCursorStateChanged();
        if (useDirectRenderThread.load(std::memory_order_acquire)) {
            renderWake.notify_one();
        } else if (self.lastPixel && view.window) {
            dispatch_async(dispatch_get_main_queue(), ^{ [view draw]; });
        }
    }
}
-(void)windowDidChangeScreen:(NSNotification *)notification {
    refreshTopInset(notification.object);
    self.needsRedraw = YES;
    renderNeedsRedraw.store(true, std::memory_order_release);
}
-(void)windowDidEnterFullScreen:(NSNotification *)notification {
    refreshTopInset(notification.object);
    rememberWindow(notification.object);
    if (desktopInput) { syncSysKeyTap(notification.object); inputTitle(notification.object); }
    pendingNonClientActivate = false;
    syncMouseCaptureForWindow(notification.object);
    self.needsRedraw = YES;
    renderNeedsRedraw.store(true, std::memory_order_release);
    StreamMetalView *v = gStreamView;
    if (v) {
        [v refreshCursor];
        if (useDirectRenderThread.load(std::memory_order_acquire)) renderWake.notify_one();
        else if (self.lastPixel) dispatch_async(dispatch_get_main_queue(), ^{ [v draw]; });
    }
}
-(void)windowDidExitFullScreen:(NSNotification *)notification {
    refreshTopInset(notification.object);
    fitWindowToVideo(notification.object);
    rememberWindow(notification.object);
    if (desktopInput) { syncSysKeyTap(notification.object); inputTitle(notification.object); }
    syncMouseCaptureForWindow(notification.object);
    self.needsRedraw = YES;
    renderNeedsRedraw.store(true, std::memory_order_release);
    StreamMetalView *v = gStreamView;
    if (v) {
        [v refreshCursor];
        if (useDirectRenderThread.load(std::memory_order_acquire)) renderWake.notify_one();
        else if (self.lastPixel) dispatch_async(dispatch_get_main_queue(), ^{ [v draw]; });
    }
}
-(void)drawInMTKView:(MTKView *)view {
    [self drawVideo:view offscreen:nil];
}
-(BOOL)renderDirect:(CVPixelBufferRef)pixel toTexture:(id<MTLTexture>)texture commands:(id<MTLCommandBuffer>)commands {
    [self ensurePipelines:texture.pixelFormat];
    if (!_texCache || !_pipeBGRA || !_pipeNV12 || !_pipeP010 || !_pipePlanar3) return NO;
    static constexpr OSType kPF_444v = '444v';
    static constexpr OSType kPF_444f = '444f';
    static constexpr OSType kPF_x444 = 'x444';
    static constexpr OSType kPF_xf44 = 'xf44';
    OSType pf = CVPixelBufferGetPixelFormatType(pixel);
    bool isBGRA = (pf == kCVPixelFormatType_32BGRA);
    bool isNV12 = (pf == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
                   pf == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
    bool isP010 = (pf == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
                   pf == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange);
    bool isNV24 = (pf == kPF_444v || pf == kPF_444f);
    bool isP410 = (pf == kPF_x444 || pf == kPF_xf44);
    bool isPlanar3_8 = (pf == kCVPixelFormatType_420YpCbCr8Planar ||
                        pf == kCVPixelFormatType_420YpCbCr8PlanarFullRange);
    if (!isBGRA && !isNV12 && !isP010 && !isNV24 && !isP410 && !isPlanar3_8) return NO;
    if (isNV24 || isP410) {
        activeYuv444.store(true, std::memory_order_relaxed);
        if (!loggedYuv444.exchange(true, std::memory_order_relaxed)) {
            fprintf(stderr, "yuv444=1\n");
            fflush(stderr);
        }
    } else if (isNV12 || isP010 || isPlanar3_8) {
        activeYuv444.store(false, std::memory_order_relaxed);
    }

    if ((++_renderCount % 120) == 0 && _texCache) {
        CVMetalTextureCacheFlush(_texCache, 0);
    }

    size_t w = CVPixelBufferGetWidth(pixel);
    size_t h = CVPixelBufferGetHeight(pixel);
    CVMetalTextureRef mt0 = nullptr, mt1 = nullptr, mt2 = nullptr;
    id<MTLTexture> tex0 = nil, tex1 = nil, tex2 = nil;
    if (isBGRA) {
        if (CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, _texCache, pixel, nullptr,
                MTLPixelFormatBGRA8Unorm, w, h, 0, &mt0) != kCVReturnSuccess) return NO;
        tex0 = CVMetalTextureGetTexture(mt0);
    } else if (isPlanar3_8) {
        size_t uw = CVPixelBufferGetWidthOfPlane(pixel, 1);
        size_t uh = CVPixelBufferGetHeightOfPlane(pixel, 1);
        size_t vw = CVPixelBufferGetWidthOfPlane(pixel, 2);
        size_t vh = CVPixelBufferGetHeightOfPlane(pixel, 2);
        if (CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, _texCache, pixel, nullptr,
                MTLPixelFormatR8Unorm, w, h, 0, &mt0) != kCVReturnSuccess ||
            CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, _texCache, pixel, nullptr,
                MTLPixelFormatR8Unorm, uw, uh, 1, &mt1) != kCVReturnSuccess ||
            CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, _texCache, pixel, nullptr,
                MTLPixelFormatR8Unorm, vw, vh, 2, &mt2) != kCVReturnSuccess) {
            if (mt0) CFRelease(mt0);
            if (mt1) CFRelease(mt1);
            if (mt2) CFRelease(mt2);
            return NO;
        }
        tex0 = CVMetalTextureGetTexture(mt0);
        tex1 = CVMetalTextureGetTexture(mt1);
        tex2 = CVMetalTextureGetTexture(mt2);
    } else {
        size_t cw = CVPixelBufferGetWidthOfPlane(pixel, 1);
        size_t ch = CVPixelBufferGetHeightOfPlane(pixel, 1);
        bool is10 = isP010 || isP410;
        MTLPixelFormat yFmt = is10 ? MTLPixelFormatR16Unorm : MTLPixelFormatR8Unorm;
        MTLPixelFormat uvFmt = is10 ? MTLPixelFormatRG16Unorm : MTLPixelFormatRG8Unorm;
        if (CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, _texCache, pixel, nullptr,
                yFmt, w, h, 0, &mt0) != kCVReturnSuccess ||
            CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, _texCache, pixel, nullptr,
                uvFmt, cw, ch, 1, &mt1) != kCVReturnSuccess) {
            if (mt0) CFRelease(mt0);
            if (mt1) CFRelease(mt1);
            return NO;
        }
        tex0 = CVMetalTextureGetTexture(mt0);
        tex1 = CVMetalTextureGetTexture(mt1);
    }

    CGRect clean = CVImageBufferGetCleanRect(pixel);
    if (clean.size.width < 1.0 || clean.size.height < 1.0 ||
        clean.origin.x < 0.0 || clean.origin.y < 0.0 ||
        CGRectGetMaxX(clean) > double(w) + 0.5 || CGRectGetMaxY(clean) > double(h) + 0.5) {
        clean = CGRectMake(0, 0, double(w), double(h));
    }
    CGRect bounds = CGRectMake(0, 0, texture.width, texture.height);
    CGRect target = videoRect(clearOfNotch(bounds, clean.size,
        gTopInset.load(std::memory_order_relaxed) * bounds.size.height, false), clean.size);
    ShaderUniforms uni{};
    uni.rectMin[0] = float(target.origin.x / bounds.size.width);
    uni.rectMin[1] = float(target.origin.y / bounds.size.height);
    uni.rectSize[0] = float(target.size.width / bounds.size.width);
    uni.rectSize[1] = float(target.size.height / bounds.size.height);
    uni.texSize[0] = float(w);
    uni.texSize[1] = float(h);
    uni.uvMin[0] = float(clean.origin.x / double(w));
    uni.uvMin[1] = float(clean.origin.y / double(h));
    uni.uvSize[0] = float(clean.size.width / double(w));
    uni.uvSize[1] = float(clean.size.height / double(h));
    uni.fullRange = (pf == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange ||
                     pf == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange ||
                     pf == kCVPixelFormatType_420YpCbCr8PlanarFullRange ||
                     pf == kPF_444f || pf == kPF_xf44) ? 1 : 0;
    CFTypeRef mat = CVBufferCopyAttachment(pixel, kCVImageBufferYCbCrMatrixKey, nullptr);
    if (mat) {
        uni.isBT2020 = CFEqual(mat, kCVImageBufferYCbCrMatrix_ITU_R_2020) ? 1 : 0;
        uni.isBT601 = CFEqual(mat, kCVImageBufferYCbCrMatrix_ITU_R_601_4) ? 1 : 0;
        CFRelease(mat);
    }
    CFTypeRef trc = CVBufferCopyAttachment(pixel, kCVImageBufferTransferFunctionKey, nullptr);
    if (trc) {
        uni.isHDR = (CFEqual(trc, kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ) ||
                     CFEqual(trc, kCVImageBufferTransferFunction_ITU_R_2100_HLG)) ? 1 : 0;
        CFRelease(trc);
    }
    uni.isEDR = (texture.pixelFormat == MTLPixelFormatRGBA16Float) ? 1 : 0;

    const bool fullCover = fabs(target.size.width - bounds.size.width) < 0.5 &&
                           fabs(target.size.height - bounds.size.height) < 0.5;
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = texture;
    rpd.colorAttachments[0].loadAction = fullCover ? MTLLoadActionDontCare : MTLLoadActionClear;
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    rpd.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1);
    id<MTLRenderCommandEncoder> enc = [commands renderCommandEncoderWithDescriptor:rpd];
    bool use10 = isP010 || isP410;
    id<MTLRenderPipelineState> pipe = isBGRA ? _pipeBGRA : (isPlanar3_8 ? _pipePlanar3 : (use10 ? _pipeP010 : _pipeNV12));
    [enc setRenderPipelineState:pipe];
    [enc setVertexBytes:&uni length:sizeof(uni) atIndex:0];
    [enc setFragmentTexture:tex0 atIndex:0];
    if (!isBGRA) {
        [enc setFragmentTexture:tex1 atIndex:1];
        if (isPlanar3_8) {
            [enc setFragmentTexture:tex2 atIndex:2];
        }
    }
    [enc setFragmentBytes:&uni length:sizeof(uni) atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4];
    [enc endEncoding];

    [commands addCompletedHandler:^(id<MTLCommandBuffer>) {
        if (mt0) CFRelease(mt0);
        if (mt1) CFRelease(mt1);
        if (mt2) CFRelease(mt2);
    }];
    return YES;
}
-(void)drawVideoLayer:(CAMetalLayer *)layer view:(MTKView *)view offscreen:(id<MTLTexture>)target {
    if ((submitted.load() - completed.load()) + (redraws.load() - redrawn.load()) >= 2) return;
    CVPixelBufferRef frame = nullptr;
    CFTimeInterval enqAt = 0;
    bool finished = done.load();
    bool doRedraw = false;
    {
        std::lock_guard<std::mutex> guard(gate);
        frame = latest;
        enqAt = latestEnqueueTime;
        latest = nullptr;
        hasPendingFrame.store(false, std::memory_order_release);
        doRedraw = renderNeedsRedraw.exchange(false, std::memory_order_acq_rel) || self.needsRedraw;
    }
    if (!frame) {
        if (finished) {
            if (completed.load() != submitted.load() || redrawn.load() != redraws.load()) return;
            bool shouldFinish = false;
            {
                std::lock_guard<std::mutex> guard(gate);
                if (!closed) {
                    closed = true;
                    shouldFinish = true;
                }
            }
            if (!shouldFinish) return;
            [self clearLastFrame];
            gStageStats.printSummary();
            if (failure || !submitted.load() || gpuErrors || decoded != submitted.load() + replaced + unavailable.load()) {
                _exit(1);
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                if (gRenderThread.joinable()) gRenderThread.join();
                [NSApp terminate:nil];
            });
            return;
        }
        if (!doRedraw || !self.lastPixel) return;
    }
    if (!target && layer && activeHdr.load(std::memory_order_relaxed) &&
        layer.pixelFormat != MTLPixelFormatRGBA16Float) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (view && view.window && view.window.screen &&
                view.window.screen.maximumPotentialExtendedDynamicRangeColorComponentValue > 1.0 &&
                view.colorPixelFormat != MTLPixelFormatRGBA16Float) {
                view.colorPixelFormat = MTLPixelFormatRGBA16Float;
                layer.wantsExtendedDynamicRangeContent = YES;
                static CGColorSpaceRef edrSpace = CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearDisplayP3);
                if (edrSpace) layer.colorspace = edrSpace;
            }
        });
    }
    if (!target && layer && !activeHdr.load(std::memory_order_relaxed) &&
        layer.pixelFormat == MTLPixelFormatRGBA16Float) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (view && !activeHdr.load(std::memory_order_relaxed)) {
                view.colorPixelFormat = MTLPixelFormatBGRA8Unorm;
                layer.wantsExtendedDynamicRangeContent = NO;
                layer.colorspace = sdrLayerColorSpace();
            }
        });
    }
    const CFTimeInterval renStart = CACurrentMediaTime();
    id<CAMetalDrawable> surface = target ? nil : (layer ? [layer nextDrawable] : view.currentDrawable);
    if (frame && surface) {
        // The wait for a drawable can last a whole refresh. A picture that arrived meanwhile is newer.
        std::lock_guard<std::mutex> guard(gate);
        if (latest) {
            CVPixelBufferRelease(frame);
            frame = latest;
            enqAt = latestEnqueueTime;
            latest = nullptr;
            hasPendingFrame.store(false, std::memory_order_release);
            ++replaced;
        }
    }
    const double qMs = (frame && enqAt > 0.0) ? fmax(0.0, (renStart - enqAt) * 1000.0) : 0.0;
    id<MTLTexture> texture = target ?: surface.texture;
    id<MTLCommandBuffer> commands = [self.queue commandBuffer];
    if (!texture || !commands) {
        if (frame) {
            if (layer || view) {
                bool putBack = false;
                {
                    std::lock_guard<std::mutex> guard(gate);
                    if (!closed && !latest) {
                        latest = frame;
                        latestEnqueueTime = enqAt;
                        hasPendingFrame.store(true, std::memory_order_release);
                        putBack = true;
                    } else {
                        ++replaced;
                    }
                }
                if (!putBack) CVPixelBufferRelease(frame);
                if (useDirectRenderThread.load(std::memory_order_acquire)) {
                    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 8 * NSEC_PER_MSEC), dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{
                        renderWake.notify_one();
                    });
                } else if (view) {
                    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 8 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
                        requestDraw(view);
                    });
                }
            } else {
                ++unavailable;
                CVPixelBufferRelease(frame);
            }
        }
        return;
    }
    if (frame) {
        if (_lastPixel) CVPixelBufferRelease(_lastPixel);
        _lastPixel = CVPixelBufferRetain(frame);
        self.lastImage = nil;
    }
    CVPixelBufferRef sourcePixel = CVPixelBufferRetain(_lastPixel);
    const size_t fullW = CVPixelBufferGetWidth(sourcePixel);
    const size_t fullH = CVPixelBufferGetHeight(sourcePixel);
    CGRect clean = CVImageBufferGetCleanRect(sourcePixel);
    if (clean.size.width < 1.0 || clean.size.height < 1.0 ||
        clean.origin.x < 0.0 || clean.origin.y < 0.0 ||
        CGRectGetMaxX(clean) > double(fullW) + 0.5 || CGRectGetMaxY(clean) > double(fullH) + 0.5) {
        clean = CGRectMake(0, 0, double(fullW), double(fullH));
    }
    const int vw = int(llround(clean.size.width));
    const int vh = int(llround(clean.size.height));
    const int prevW = gVideoW.exchange(vw, std::memory_order_relaxed);
    const int prevH = gVideoH.exchange(vh, std::memory_order_relaxed);
    self.needsRedraw = NO;
    if (vw != prevW || vh != prevH) {
        dispatch_async(dispatch_get_main_queue(), ^{
            videoSize = CGSizeMake(vw, vh);
            fitWindowToVideo(gPlayerWindow);
            if (mouseCaptured && gPlayerWindow) syncMouseCaptureForWindow(gPlayerWindow);
            else handleCursorStateChanged();
        });
    }

    if (![self renderDirect:sourcePixel toTexture:texture commands:commands]) {
        if (!target && (texture.usage & MTLTextureUsageShaderWrite) == 0) {
            CVPixelBufferRelease(sourcePixel);
            if (frame) CVPixelBufferRelease(frame);
            self.needsRedraw = YES;
            renderNeedsRedraw.store(true, std::memory_order_release);
            dispatch_async(dispatch_get_main_queue(), ^{
                if (view && view.framebufferOnly) {
                    view.framebufferOnly = NO;
                    [view draw];
                }
            });
            return;
        }
        if (!self.lastImage) {
            self.lastImage = [CIImage imageWithCVPixelBuffer:sourcePixel options:@{kCIImageToneMapHDRtoSDR: @YES}];
        }
        static CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        renderVideo(self.context, self.lastImage, texture, commands, space,
            gTopInset.load(std::memory_order_relaxed));
    }

    [commands addCompletedHandler:^(id<MTLCommandBuffer> buffer) {
        if (buffer.status != MTLCommandBufferStatusCompleted) ++gpuErrors;
        if (frame) {
            const CFTimeInterval renDone = CACurrentMediaTime();
            gStageStats.recordQueueAndRender(qMs, fmax(0.0, (renDone - renStart) * 1000.0), renDone);
        }
        CVPixelBufferRelease(sourcePixel);
        if (frame) { CVPixelBufferRelease(frame); ++completed; }
        else ++redrawn;
        if (useDirectRenderThread.load(std::memory_order_acquire)) {
            renderWake.notify_one();
        } else {
            if (hasPendingFrame.load(std::memory_order_acquire) && view) {
                requestDraw(view);
            }
            if (done.load() && completed.load() == submitted.load() && redrawn.load() == redraws.load() && view) {
                dispatch_async(dispatch_get_main_queue(), ^{ [view draw]; });
            }
        }
    }];
    if (surface) {
        if (frame && announceImage.load(std::memory_order_relaxed)) {
            [surface addPresentedHandler:^(id<MTLDrawable> drawable) {
                // Zero when the drawable was dropped instead of shown.
                if (drawable.presentedTime > 0 && announceImage.exchange(false, std::memory_order_relaxed)) {
                    fprintf(stderr, "first_frame_rendered=1 size=%dx%d codec=%s\n",
                            vw, vh, overlayCodecName(activeCodecId.load(std::memory_order_relaxed)));
                    fflush(stderr);
                }
            }];
        }
        static const bool pacingOn = enabledFlag("STREAM_FRAME_PACING");
        static const double pacingMinDur = []() -> double {
            const char *v = getenv("STREAM_CLIENT_FPS");
            int fps = v ? atoi(v) : 60;
            if (fps < 10 || fps > 500) fps = 60;
            return fmin(0.030, fmax(0.002, 0.85 / double(fps)));
        }();
        if (pacingOn && frame) {
            [commands presentDrawable:surface afterMinimumDuration:pacingMinDur];
        } else {
            [commands presentDrawable:surface];
        }
    }
    if (frame) ++submitted; else ++redraws;
    [commands commit];
}
-(void)drawVideo:(MTKView *)view offscreen:(id<MTLTexture>)target {
    [self drawVideoLayer:nil view:view offscreen:target];
}
@end

enum class OverlayHealth : int { Good = 0, Warn = 1, Bad = 2 };

struct SessionAccess {
    bool valid = false;
    uint8_t requested = 0, allowed = 0, mic = 0;
    bool desktop = false, shared = false;
};

static bool parseSessionAccess(const uint8_t *buf, size_t len, SessionAccess &out) {
    if (len != 6 || buf[0] != 'P' || (buf[2] & ~buf[1]) || buf[3] > 4) return false;
    out = {true, buf[1], buf[2], buf[3], buf[4] != 0, buf[5] != 0};
    return true;
}

static void appendAccess(NSMutableArray<NSString *> *lines, const SessionAccess &access) {
    const char *local = getenv("STREAM_LOCAL_ACCESS");
    if (local && strlen(local) == 4) {
        auto state = [&](int i) { return local[i] == '1' ? @"sim" : @"não"; };
        [lines addObject:[NSString stringWithFormat:@"Mac     Gravação de tela %@ · Acessibilidade %@", state(0), state(1)]];
        [lines addObject:[NSString stringWithFormat:@"        Microfone %@ · Câmera %@", state(2), state(3)]];
    }
    if (!access.valid) return;
    auto extra = [&](unsigned bit) {
        if (!(access.requested & bit)) return @"não pedido";
        return access.allowed & bit ? @"sim" : @"não";
    };
    NSArray *mic = @[@"não pedido", @"recusado", @"permitido", @"indisponível", @"fora do modo senha"];
    NSString *control = access.desktop ? @"completo" : (access.shared ? @"compartilhado" : @"limitado ou só visualização");
    [lines addObject:[NSString stringWithFormat:@"Host    Controle %@ · Mic %@", control, mic[access.mic]]];
    [lines addObject:[NSString stringWithFormat:@"        Webcam %@ · Clipboard %@", extra(2 | 8), extra(1)]];
    [lines addObject:[NSString stringWithFormat:@"        Apps %@ · Seleção de tela %@", extra(16), extra(4)]];
    [lines addObject:enabledFlag("STREAM_CLIENT_VIRTUAL_DISPLAY") ?
        @"        Monitor virtual: sem confirmação" : @"        Monitor virtual: não pedido"];
}

struct NetTelemetry {
    SessionAccess access{};
    bool valid = false;
    double rttMs = 0;
    uint32_t kbps = 0;
    uint32_t delivered = 0;
    uint32_t lost = 0;
    uint32_t recovered = 0;
    uint32_t nacks = 0;
    uint32_t late = 0;
    uint32_t targetKbps = 0;
    uint32_t maximumKbps = 0;
};

struct OverlaySnapshot {
    int codecId = 0;
    int width = 0;
    int height = 0;
    bool hdr = false;
    bool yuv444 = false;
    const char *sessionMode = nullptr;
    const char *profile = nullptr;
    bool mouse = false;
    bool relative = false;
    bool automatic = false;
    double rxFps = 0;
    double renderFps = 0;
    double bitrateKbps = 0;
    double decodeMs = 0;
    unsigned superseded = 0;
    unsigned supersededDelta = 0;
    unsigned unavailable = 0;
    unsigned gpuErrors = 0;
    double recentLossPct = -1.0;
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

static double overlayEffectiveLoss(const OverlaySnapshot &s) {
    return s.recentLossPct >= 0.0 ? s.recentLossPct : overlayLossPercent(s.net);
}

static OverlayHealth overlayHealth(const OverlaySnapshot &s) {
    const double loss = overlayEffectiveLoss(s);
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

// The encoder moves in steps of 5%, so less than that is not a limit worth showing.
static NSString *formatOverlayLimit(const NetTelemetry &net) {
    if (!net.valid || !net.targetKbps || uint64_t(net.targetKbps) * 100 >= uint64_t(net.maximumKbps) * 95) return nil;
    return [NSString stringWithFormat:@"Limite  %@ de %@ pela rede",
        formatOverlayKbps(net.targetKbps), formatOverlayKbps(net.maximumKbps)];
}

// What the mouse does now, which may differ from what the profile started with.
static NSString *formatOverlayMode(const OverlaySnapshot &s) {
    if (!s.mouse) return nil;
    return [NSString stringWithFormat:@"Modo    %@  ·  %@", s.relative ? @"Jogo" : @"Desktop",
        s.automatic ? @"automático" : @"fixo"];
}

static NSString *formatOverlayProfile(const OverlaySnapshot &s) {
    NSString *name = s.profile && *s.profile ? [NSString stringWithUTF8String:s.profile] : nil;
    if (!name && s.sessionMode && !strcmp(s.sessionMode, "game")) name = @"Jogos";
    else if (!name && s.sessionMode && !strcmp(s.sessionMode, "desktop")) name = @"Desktop";
    return name ? [@"Perfil  " stringByAppendingString:name] : nil;
}

static NSString *formatOverlayLines(const OverlaySnapshot &s) {
    NSString *res = (s.width > 0 && s.height > 0)
        ? [NSString stringWithFormat:@"%d×%d", s.width, s.height]
        : @"aguardando";
    NSString *rate = formatOverlayKbps(s.net.valid && s.net.kbps > 0 ? double(s.net.kbps) : s.bitrateKbps);
    NSString *dec = s.decodeMs > 0.005 ? [NSString stringWithFormat:@"%.1f ms", s.decodeMs] : @"—";
    NSMutableArray<NSString *> *lines = [NSMutableArray array];
    NSString *chroma = s.yuv444 ? @"4:4:4" : @"4:2:0";
    [lines addObject:[NSString stringWithFormat:@"STREAM  ·  %s  ·  %@  ·  %@  ·  %@  ·  Metal",
        overlayCodecName(s.codecId), res, s.hdr ? @"HDR" : @"SDR", chroma]];
    if (NSString *mode = formatOverlayMode(s)) [lines addObject:mode];
    if (NSString *profile = formatOverlayProfile(s)) [lines addObject:profile];
    [lines addObject:[NSString stringWithFormat:@"FPS     %.1f rx  ·  %.1f tela", s.rxFps, s.renderFps]];
    [lines addObject:[NSString stringWithFormat:@"Taxa    %@  ·  Dec %@", rate, dec]];
    if (NSString *limit = formatOverlayLimit(s.net)) [lines addObject:limit];
    if (s.net.valid) {
        [lines addObject:[NSString stringWithFormat:@"Rede    %.1f ms RTT  ·  Perda %.1f%%  ·  FEC %u  ·  IDR %u",
            s.net.rttMs, overlayEffectiveLoss(s), s.net.recovered, s.net.nacks]];
    }
    [lines addObject:[NSString stringWithFormat:@"Fila    Subst %u  ·  Indisp %u  ·  GPU %u",
        s.superseded, s.unavailable, s.gpuErrors]];
    appendAccess(lines, s.net.access);
    [lines addObject:@"Ctrl+Alt+Shift+O overlay  ·  X tela cheia  ·  Z liberar mouse"];
    return [lines componentsJoinedByString:@"\n"];
}

static bool parseNetTelemetry(const uint8_t *buf, size_t len, NetTelemetry &out) {
    if (len != 36) return false;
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
    out.targetKbps = u32(28);
    out.maximumKbps = u32(32);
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

static void requestFullscreenRedraw() {
    renderNeedsRedraw.store(true, std::memory_order_release);
    StreamMetalView *v = gStreamView;
    if (v) {
        [v setNeedsDisplay:YES];
        [v refreshCursor];
        if (useDirectRenderThread.load(std::memory_order_acquire)) {
            renderWake.notify_one();
        } else if ([v.delegate isKindOfClass:Renderer.class] && ((Renderer *)v.delegate).lastPixel) {
            dispatch_async(dispatch_get_main_queue(), ^{ [v draw]; });
        }
    } else if (useDirectRenderThread.load(std::memory_order_acquire)) {
        renderWake.notify_one();
    }
    handleCursorStateChanged();
}

static void setTrueFullscreen(NSWindow *window, bool enter) {
    if (!window) return;
    if ((window.styleMask & NSWindowStyleMaskFullScreen) != 0) return;
    if (enter) {
        if (gTrueFullscreen) {
            syncFullscreenWindowLevel(window);
            syncSysKeyTap(window);
            return;
        }
        rememberWindow(window);
        gSavedWindowedFrame = window.frame;
        gHasSavedWindowedFrame = true;
        NSScreen *screen = window.screen ?: NSScreen.mainScreen;
        NSRect targetFrame = screen ? screen.frame : NSMakeRect(0, 0, 1920, 1080);
        gFullscreenTransition = true;
        gTrueFullscreen = true;
        [window setStyleMask:NSWindowStyleMaskBorderless];
        window.hasShadow = NO;
        [window setFrame:targetFrame display:YES];
        refreshTopInset(window);
        [window setLevel:NSMainMenuWindowLevel + 1];
        [window makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES];
        gFullscreenTransition = false;
        pendingNonClientActivate = false;
        syncMouseCaptureForWindow(window);
        syncSysKeyTap(window);
        if (desktopInput) inputTitle(window);
        requestFullscreenRedraw();
    } else {
        if (!gTrueFullscreen) return;
        gFullscreenTransition = true;
        gTrueFullscreen = false;
        syncConfinement();
        @try {
            [NSApp setPresentationOptions:NSApplicationPresentationDefault];
        } @catch (NSException *) {}
        [window setLevel:NSNormalWindowLevel];
        [window setStyleMask:kWindowedStyleMask];
        window.hasShadow = YES;
        if (gHasSavedWindowedFrame && gSavedWindowedFrame.size.width >= 320 &&
            gSavedWindowedFrame.size.height >= 240) {
            [window setFrame:gSavedWindowedFrame display:YES];
        } else {
            placeFirstTime(window);
        }
        refreshTopInset(window);
        if (desktopInput) {
            inputTitle(window);
        } else {
            window.title = mic
                ? (muted ? @"Stream · Microfone silenciado · F8 liga" : @"Stream · Microfone ativo · F8 silencia")
                : @"Stream · Metal";
        }
        [window makeKeyAndOrderFront:nil];
        gFullscreenTransition = false;
        fitWindowToVideo(window);
        syncMouseCaptureForWindow(window);
        syncSysKeyTap(window);
        requestFullscreenRedraw();
    }
    rememberWindow(window);
}

static void togglePlayerFullscreen(NSWindow *window) {
    if (window && (window.styleMask & NSWindowStyleMaskFullScreen) != 0) {
        [window toggleFullScreen:nil];
    } else {
        setTrueFullscreen(window, !gTrueFullscreen);
    }
}

static void minimizePlayerWindow(NSWindow *window) {
    if (gTrueFullscreen) setTrueFullscreen(window, false);
    [window miniaturize:nil];
}

@interface StatusBannerView : NSView
@property(strong) NSTextField *titleLabel;
@property(strong) NSTextField *detailLabel;
-(void)setMessage:(NSString *)title detail:(NSString *)detail isError:(BOOL)isError;
@end

@implementation StatusBannerView
-(instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.translatesAutoresizingMaskIntoConstraints = NO;
    self.wantsLayer = YES;
    self.layer.backgroundColor = [[NSColor colorWithSRGBRed:0.06 green:0.08 blue:0.12 alpha:0.88] CGColor];
    self.layer.cornerRadius = 12;
    self.layer.borderWidth = 1;
    self.layer.borderColor = [[NSColor colorWithWhite:1.0 alpha:0.18] CGColor];

    _titleLabel = [NSTextField wrappingLabelWithString:@"Aguardando primeiro quadro de vídeo…"];
    _titleLabel.translatesAutoresizingMaskIntoConstraints = NO;
    _titleLabel.editable = NO;
    _titleLabel.selectable = NO;
    _titleLabel.bezeled = NO;
    _titleLabel.drawsBackground = NO;
    _titleLabel.alignment = NSTextAlignmentCenter;
    _titleLabel.font = [NSFont systemFontOfSize:14 weight:NSFontWeightSemibold];
    _titleLabel.textColor = [NSColor colorWithWhite:0.97 alpha:0.98];
    [self addSubview:_titleLabel];

    _detailLabel = [NSTextField wrappingLabelWithString:@"Conectado ao Host · inicializando decodificador Metal"];
    _detailLabel.translatesAutoresizingMaskIntoConstraints = NO;
    _detailLabel.editable = NO;
    _detailLabel.selectable = NO;
    _detailLabel.bezeled = NO;
    _detailLabel.drawsBackground = NO;
    _detailLabel.alignment = NSTextAlignmentCenter;
    _detailLabel.font = [NSFont systemFontOfSize:12 weight:NSFontWeightRegular];
    _detailLabel.textColor = [NSColor colorWithWhite:0.78 alpha:0.95];
    [self addSubview:_detailLabel];

    [NSLayoutConstraint activateConstraints:@[
        [self.widthAnchor constraintLessThanOrEqualToConstant:480],
        [_titleLabel.topAnchor constraintEqualToAnchor:self.topAnchor constant:16],
        [_titleLabel.leadingAnchor constraintEqualToAnchor:self.leadingAnchor constant:20],
        [_titleLabel.trailingAnchor constraintEqualToAnchor:self.trailingAnchor constant:-20],
        [_detailLabel.topAnchor constraintEqualToAnchor:_titleLabel.bottomAnchor constant:6],
        [_detailLabel.leadingAnchor constraintEqualToAnchor:self.leadingAnchor constant:20],
        [_detailLabel.trailingAnchor constraintEqualToAnchor:self.trailingAnchor constant:-20],
        [_detailLabel.bottomAnchor constraintEqualToAnchor:self.bottomAnchor constant:-16]
    ]];
    return self;
}
-(NSView *)hitTest:(NSPoint)point {
    (void)point;
    return nil;
}
-(void)setMessage:(NSString *)title detail:(NSString *)detail isError:(BOOL)isError {
    _titleLabel.stringValue = title;
    _detailLabel.stringValue = detail;
    self.layer.borderColor = (isError
        ? [NSColor colorWithSRGBRed:1.0 green:0.42 blue:0.42 alpha:0.65]
        : [NSColor colorWithWhite:1.0 alpha:0.18]).CGColor;
}
@end

@interface MouseToastView : NSView
@property(strong) NSTextField *label;
@property(assign) uint64_t generation;
-(void)showMessage:(NSString *)text persistent:(BOOL)persistent;
-(void)hideToast;
@end

@implementation MouseToastView
-(instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.translatesAutoresizingMaskIntoConstraints = NO;
    self.wantsLayer = YES;
    self.layer.backgroundColor = [[NSColor colorWithSRGBRed:0.055 green:0.075 blue:0.115 alpha:0.90] CGColor];
    self.layer.cornerRadius = 10;
    self.layer.borderWidth = 1;
    self.layer.borderColor = [[NSColor colorWithWhite:1.0 alpha:0.20] CGColor];
    self.hidden = YES;

    _label = [NSTextField labelWithString:@""];
    _label.translatesAutoresizingMaskIntoConstraints = NO;
    _label.editable = NO;
    _label.selectable = NO;
    _label.bezeled = NO;
    _label.drawsBackground = NO;
    _label.alignment = NSTextAlignmentCenter;
    _label.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    _label.textColor = [NSColor colorWithWhite:0.96 alpha:0.98];
    [self addSubview:_label];

    [NSLayoutConstraint activateConstraints:@[
        [_label.leadingAnchor constraintEqualToAnchor:self.leadingAnchor constant:14],
        [_label.trailingAnchor constraintEqualToAnchor:self.trailingAnchor constant:-14],
        [_label.topAnchor constraintEqualToAnchor:self.topAnchor constant:7],
        [_label.bottomAnchor constraintEqualToAnchor:self.bottomAnchor constant:-7]
    ]];
    return self;
}
-(NSView *)hitTest:(NSPoint)point {
    (void)point;
    return nil;
}
-(void)showMessage:(NSString *)text persistent:(BOOL)persistent {
    _generation += 1;
    const uint64_t gen = _generation;
    _label.stringValue = text ?: @"";
    self.layer.borderColor = (persistent
        ? [NSColor colorWithSRGBRed:1.0 green:0.78 blue:0.32 alpha:0.65]
        : [NSColor colorWithWhite:1.0 alpha:0.20]).CGColor;
    self.hidden = (_label.stringValue.length == 0);
    if (!persistent && !self.hidden) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2500 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
            if (self.generation == gen) self.hidden = YES;
        });
    }
}
-(void)hideToast {
    _generation += 1;
    self.hidden = YES;
}
@end

static MouseToastView *mouseToast = nil;
static void showMouseToast(NSString *text, bool persistent) {
    if (!mouseToast) return;
    if ([NSThread isMainThread]) {
        [mouseToast showMessage:text persistent:persistent];
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{
            [mouseToast showMessage:text persistent:persistent];
        });
    }
}

// Short notices that arrive as one byte. They match `Notice` in desktop/src/notice.rs.
static NSString *quickNotice(uint8_t code) {
    switch (code) {
    case 16: return @"Grande demais para copiar (limite de 3,9 MB)";
    case 17: return @"Só dá para copiar um arquivo por vez";
    case 18: return @"Atualize o Stream no outro computador para copiar textos grandes";
    case 19: return @"Microfone desconectado";
    case 20: return @"Microfone de volta";
    default: return nil;
    }
}

#ifndef STREAM_METAL_TEST
static OverlayHUDView *overlayHud = nil;
static StatusBannerView *statusBanner = nil;
static NetTelemetry latestNet{};
// The network dropped and the last frame stays on screen until it comes back.
static bool linkLost = false;
// The computer cannot capture its screen, for example while Windows is locked.
static bool captureLost = false;
static void drainStatsSocket() {
    static const char *value = getenv("STREAM_STATS_FD");
    static int fd = value ? atoi(value) : -1;
    if (fd < 3) return;
    uint8_t buf[36];
    for (int i = 0; i < 16; ++i) {
        const ssize_t size = recv(fd, buf, sizeof(buf), MSG_DONTWAIT);
        if (size <= 0) break;
        if (size == 1 && buf[0] > 2) {
            if (NSString *notice = quickNotice(buf[0])) showPlayerToast(notice, false);
        } else if (size == 1) {
            linkLost = buf[0] == 1;
            captureLost = buf[0] == 2;
            // The next session in this window has its own first image.
            if (linkLost) { latestNet.access = {}; announceImage.store(true, std::memory_order_relaxed); }
        } else if (size == 6) parseSessionAccess(buf, 6, latestNet.access);
        else parseNetTelemetry(buf, size_t(size), latestNet);
    }
}
static void syncOverlayVisibility() {
    if (overlayHud) overlayHud.hidden = !overlayVisible;
}
int main() {
    signal(SIGPIPE, SIG_IGN);
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        id<MTLDevice> gpu = MTLCreateSystemDefaultDevice();
        if (!gpu) return 1;
        NSRect rect = NSMakeRect(0, 0, 960, 540);
        NSWindow *window = [[StreamPlayerWindow alloc] initWithContentRect:rect
            styleMask:kWindowedStyleMask
            backing:NSBackingStoreBuffered defer:NO];
        window.collectionBehavior = NSWindowCollectionBehaviorFullScreenPrimary;
        StreamMetalView *view = [[StreamMetalView alloc] initWithFrame:rect device:gpu];
        gStreamView = view;
        // Keep framebufferOnly=YES for Apple Silicon lossless compression & direct scanout;
        // drawVideoLayer lazily relaxes it only if the rare CoreImage fallback is ever needed.
        view.framebufferOnly = YES;
        view.autoResizeDrawable = YES;
        view.paused = YES;
        view.enableSetNeedsDisplay = NO;
        CAMetalLayer *ml = (CAMetalLayer *)view.layer;
        const bool vsyncOn = enabledFlag("STREAM_VSYNC");
        if ([ml isKindOfClass:CAMetalLayer.class]) {
            ml.displaySyncEnabled = vsyncOn;
            ml.maximumDrawableCount = 3;
            ml.presentsWithTransaction = NO;
            ml.allowsNextDrawableTimeout = YES;
            ml.colorspace = sdrLayerColorSpace();
        }
        __attribute__((objc_precise_lifetime)) Renderer *renderer = [Renderer new];
        renderer.queue = [gpu newCommandQueue];
        renderer.context = [CIContext contextWithMTLDevice:gpu options:@{kCIContextCacheIntermediates: @NO}];
        [renderer ensurePipelines:view.colorPixelFormat];
        view.delegate = renderer;
        window.delegate = renderer;
        window.contentView = view;
        window.title = @"Stream · Metal";
        startAsyncInputWriter();
        installInput(window);
        if ([ml isKindOfClass:CAMetalLayer.class] && enabledFlag("STREAM_RENDER_THREAD")) {
            useDirectRenderThread.store(true, std::memory_order_release);
            gRenderThread = std::thread([ml, view, renderer]() {
                pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
                for (;;) {
                    @autoreleasepool {
                        {
                            std::unique_lock<std::mutex> lk(gate);
                            renderWake.wait_for(lk, std::chrono::milliseconds(16), [] {
                                return closed || hasPendingFrame.load(std::memory_order_acquire) ||
                                       renderNeedsRedraw.load(std::memory_order_acquire) || done.load();
                            });
                            if (closed) break;
                        }
                        [renderer drawVideoLayer:ml view:view offscreen:nil];
                    }
                }
            });
        }

        overlayVisible = enabledFlag("STREAM_OVERLAY");
        overlayHud = [[OverlayHUDView alloc] initWithFrame:NSZeroRect];
        overlayHud.hidden = !overlayVisible;
        [view addSubview:overlayHud];
        [NSLayoutConstraint activateConstraints:@[
            [overlayHud.topAnchor constraintEqualToAnchor:view.topAnchor constant:12],
            [overlayHud.leadingAnchor constraintEqualToAnchor:view.leadingAnchor constant:12]
        ]];
        onOverlayToggle = syncOverlayVisibility;

        statusBanner = [[StatusBannerView alloc] initWithFrame:NSZeroRect];
        [view addSubview:statusBanner];
        [NSLayoutConstraint activateConstraints:@[
            [statusBanner.centerXAnchor constraintEqualToAnchor:view.centerXAnchor],
            [statusBanner.centerYAnchor constraintEqualToAnchor:view.centerYAnchor]
        ]];

        mouseToast = [[MouseToastView alloc] initWithFrame:NSZeroRect];
        [view addSubview:mouseToast];
        gToastTop = [mouseToast.topAnchor constraintEqualToAnchor:view.topAnchor constant:14];
        [NSLayoutConstraint activateConstraints:@[
            gToastTop,
            [mouseToast.centerXAnchor constraintEqualToAnchor:view.centerXAnchor]
        ]];

        // Lightweight heartbeat keeps key watchdog & gamepad polling alive without a 60 Hz display link.
        // Common modes: it must keep running while a menu is open or the window is being resized,
        // otherwise the host times out the controller and keeps the last keys and buttons held.
        [NSRunLoop.mainRunLoop addTimer:[NSTimer timerWithTimeInterval:0.05 repeats:YES block:^(NSTimer * _Nonnull) {
            // Often enough to hear of a lost link before the next session shows its image.
            drainStatsSocket();
            if (emitInput) sendInput(view, nil, true);
        }] forMode:NSRunLoopCommonModes];

        const CFTimeInterval playerStartTime = CACurrentMediaTime();
        __block bool emittedVideoTimeout = false;
        __block bool emittedDecoderFail = false;
        __block CFTimeInterval prevTick = CACurrentMediaTime();
        __block unsigned prevDecoded = 0, prevCompleted = 0, prevSuperseded = 0;
        __block uint64_t prevBytes = 0;
        __block std::vector<std::pair<uint32_t, uint32_t>> netWindow;
        [NSTimer scheduledTimerWithTimeInterval:0.5 repeats:YES block:^(NSTimer * _Nonnull) {
            drainStatsSocket();
            const CFTimeInterval now = CACurrentMediaTime();
            const double dt = fmax(0.25, now - prevTick);
            unsigned curDecoded = 0, curSuperseded = 0;
            {
                std::lock_guard<std::mutex> guard(gate);
                curDecoded = decoded;
                curSuperseded = replaced;
            }
            gStageStats.maybePrintWindow(now, curSuperseded);
            const unsigned curCompleted = completed.load(std::memory_order_relaxed);
            const uint64_t curBytes = streamBytes.load(std::memory_order_relaxed);
            double recentLoss = -1.0;
            if (latestNet.valid) {
                netWindow.push_back({latestNet.delivered, latestNet.lost});
                if (netWindow.size() > 11) netWindow.erase(netWindow.begin());
                if (netWindow.size() >= 2) {
                    const auto &old = netWindow.front();
                    const uint32_t dDel = latestNet.delivered >= old.first ? latestNet.delivered - old.first : latestNet.delivered;
                    const uint32_t dLost = latestNet.lost >= old.second ? latestNet.lost - old.second : latestNet.lost;
                    const double tot = double(dDel) + double(dLost);
                    recentLoss = tot > 0.0 ? (double(dLost) * 100.0 / tot) : 0.0;
                }
            }
            OverlaySnapshot snap{};
            snap.codecId = activeCodecId.load(std::memory_order_relaxed);
            snap.width = gVideoW.load(std::memory_order_relaxed);
            snap.height = gVideoH.load(std::memory_order_relaxed);
            snap.hdr = activeHdr.load(std::memory_order_relaxed);
            snap.yuv444 = activeYuv444.load(std::memory_order_relaxed);
            snap.sessionMode = getenv("STREAM_SESSION_MODE");
            snap.profile = getenv("STREAM_PROFILE");
            snap.mouse = mouse;
            snap.relative = relativeMode;
            snap.automatic = autoMouse;
            snap.rxFps = double(curDecoded - prevDecoded) / dt;
            snap.renderFps = double(curCompleted - prevCompleted) / dt;
            snap.bitrateKbps = double(curBytes - prevBytes) * 8.0 / (dt * 1000.0);
            snap.decodeMs = double(decodeUsEma.load(std::memory_order_relaxed)) / 1000.0;
            snap.superseded = curSuperseded;
            snap.supersededDelta = curSuperseded - prevSuperseded;
            snap.unavailable = unavailable.load(std::memory_order_relaxed);
            snap.gpuErrors = gpuErrors.load(std::memory_order_relaxed);
            snap.recentLossPct = recentLoss;
            snap.net = latestNet;
            prevTick = now;
            prevDecoded = curDecoded;
            prevCompleted = curCompleted;
            prevSuperseded = curSuperseded;
            prevBytes = curBytes;
            if (statusBanner) {
                const unsigned curGpuErrors = gpuErrors.load(std::memory_order_relaxed);
                if (curCompleted > 0) {
                    static int shownNotice = 0;
                    const int notice = linkLost ? 1 : captureLost ? 2 : 0;
                    if (notice == 1 && (statusBanner.hidden || shownNotice != 1)) {
                        [statusBanner setMessage:@"Reconectando…"
                                          detail:@"A rede caiu. A última imagem fica na tela até a conexão voltar.\nCtrl+Alt+Shift+Q para sair."
                                         isError:NO];
                    } else if (notice == 2 && (statusBanner.hidden || shownNotice != 2)) {
                        [statusBanner setMessage:@"A captura do PC foi interrompida."
                                          detail:@"O Windows pode estar bloqueado ou pedindo autorização.\nCtrl+Alt+Shift+Q para sair."
                                         isError:NO];
                    }
                    shownNotice = notice;
                    statusBanner.hidden = !notice;
                } else if (curGpuErrors >= 5) {
                    statusBanner.hidden = NO;
                    [statusBanner setMessage:@"Falha na renderização GPU Metal"
                                      detail:@"Erros repetidos ao desenhar o quadro na GPU. Pressione Ctrl+Alt+Shift+Q para sair."
                                     isError:YES];
                    if (!emittedVideoTimeout) {
                        emittedVideoTimeout = true;
                        fprintf(stderr, "player_video_timeout=1 reason=gpu_errors count=%u\n", curGpuErrors);
                        fflush(stderr);
                    }
                } else if (now - playerStartTime >= 5.0) {
                    const uint64_t pkts = rxPacketCount.load(std::memory_order_relaxed);
                    statusBanner.hidden = NO;
                    if (pkts == 0) {
                        [statusBanner setMessage:@"Nenhum quadro de vídeo recebido (5s)"
                                          detail:@"A conexão está ativa, mas 0 pacotes de vídeo chegaram do Host. Aguardando recuperação ou pressione Ctrl+Alt+Shift+Q para sair."
                                         isError:YES];
                        if (!emittedVideoTimeout) {
                            emittedVideoTimeout = true;
                            fprintf(stderr, "player_video_timeout=1 reason=no_packets\n");
                            fflush(stderr);
                        }
                    } else if (curDecoded == 0) {
                        [statusBanner setMessage:@"Decodificador sem quadros válidos"
                                          detail:@"Pacotes recebidos, mas o decodificador falhou. Solicitando recuperação automática… (Ctrl+Alt+Shift+Q para sair)"
                                         isError:YES];
                        requestIdrFromHost();
                        if (!emittedDecoderFail) {
                            emittedDecoderFail = true;
                            fprintf(stderr, "player_decoder_failed=1 packets=%llu errs=%llu\n",
                                    (unsigned long long)pkts,
                                    (unsigned long long)decodeErrorCount.load(std::memory_order_relaxed));
                            fflush(stderr);
                        }
                    } else {
                        [statusBanner setMessage:@"Quadros decodificados aguardando GPU"
                                          detail:@"Tentando exibir o primeiro quadro… Pressione Ctrl+Alt+Shift+Q para sair."
                                         isError:YES];
                        if (!emittedVideoTimeout) {
                            emittedVideoTimeout = true;
                            fprintf(stderr, "player_video_timeout=1 reason=render_stalled decoded=%u\n", curDecoded);
                            fflush(stderr);
                        }
                    }
                }
            }
            if (overlayVisible && overlayHud) [overlayHud applySnapshot:snap];
        }];

        keepDisplayAwake(true);
        if (![window setFrameUsingName:kPlayerFrame]) placeFirstTime(window);
        [window makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES];
        if (enabledFlag("STREAM_FULLSCREEN")) {
            setTrueFullscreen(window, true);
            dispatch_async(dispatch_get_main_queue(), ^{
                syncSysKeyTap(window);
            });
        }
        rememberWindow(window);
        syncMouseCaptureForWindow(window);
        [view refreshCursor];
        if (const char *cursorEnv = getenv("STREAM_CURSOR_FD")) {
            int cursorFd = atoi(cursorEnv);
            if (cursorFd >= 3) {
                std::thread(readCursorStream, cursorFd).detach();
            }
        }
        if (enabledFlag("STREAM_RAW_INPUT")) {
            std::thread(decodeRaw, view).detach();
        } else {
            std::thread(decode, getenv("STREAM_CONTAINER_MKV") != nullptr, view).detach();
        }
        [NSApp run];
    }
}
#endif
