// Synthetic events only. No OS injection or access to a paired computer.
#import <Cocoa/Cocoa.h>
#import <GameController/GameController.h>
#include <arpa/inet.h>
#include <cassert>
#include <fcntl.h>
#include <unistd.h>
static bool emitInput=true,absolute=true,mic=false,muted=false;
static uint32_t posX,posY;
static bool enabledFlag(const char*){return false;}
#include "DesktopInput.h"
int main(){
    @autoreleasepool {
        int channel[2];assert(pipe(channel)==0);
        assert(fcntl(channel[0],F_SETFL,O_NONBLOCK)==0);
        assert(dup2(channel[1],STDOUT_FILENO)!=-1);
        static bool fakeAssoc=true, fakeHidden=false, fakeHideWhenCaptured=true, fakeToastPersistent=false;
        static int assocCalls=0, hideCalls=0, toastCalls=0;
        static NSString *lastToast=nil;
        associateMouseFn=[](bool a){ fakeAssoc=a; ++assocCalls; return true; };
        cursorHideFn=[](bool h){ fakeHidden=h; ++hideCalls; };
        shouldHideOsCursorWhenCapturedFn=[]{ return fakeHideWhenCaptured; };
        onToastMessage=[](NSString *t, bool p){ lastToast=t; fakeToastPersistent=p; ++toastCalls; };
        auto check=[&](int action,int code){
            uint8_t p[24];assert(read(channel[0],p,24)==24);
            assert(p[4]==16&&p[5]==action&&p[6]==code);
        };
        auto key=[](NSEventType type,int code,NSEventModifierFlags flags=0,bool repeat=false){
            NSEvent *e=[NSEvent keyEventWithType:type location:NSZeroPoint modifierFlags:flags
                timestamp:0 windowNumber:0 context:nil characters:@"" charactersIgnoringModifiers:@""
                isARepeat:repeat keyCode:code];
            return desktopKey(nil,e);
        };
        assert(key(NSEventTypeFlagsChanged,55,NSEventModifierFlagCommand|8));check(1,0xdb);
        assert(key(NSEventTypeKeyDown,2));check(1,0x20);
        assert(key(NSEventTypeKeyUp,2));check(0,0x20);
        assert(key(NSEventTypeFlagsChanged,55));check(0,0xdb);
        assert(key(NSEventTypeKeyDown,53));check(1,1);
        assert(key(NSEventTypeKeyDown,123));check(1,0xcb);
        assert(key(NSEventTypeKeyDown,122));check(1,0x3b);
        resetDesktop();check(2,0);
        assert(key(NSEventTypeKeyDown,123,0,true));
        assert(key(NSEventTypeKeyUp,123));
        assert(key(NSEventTypeKeyDown,24));check(1,0x0d);
        assert(key(NSEventTypeKeyDown,81));
        assert(key(NSEventTypeKeyUp,24));
        assert(key(NSEventTypeKeyUp,81));check(0,0x0d);
        assert(key(NSEventTypeKeyDown,0));check(1,0x1e);
        assert(key(NSEventTypeKeyDown,2));check(1,0x20);
        assert(key(NSEventTypeKeyUp,0));check(0,0x1e);
        assert(key(NSEventTypeKeyDown,2,0,true));check(1,0x20);
        auto shortcut=NSEventModifierFlagControl|NSEventModifierFlagOption|NSEventModifierFlagShift;
        assert(key(NSEventTypeKeyDown,6,shortcut));check(2,0);
        assert(paused&&!key(NSEventTypeKeyDown,12));
        assert(key(NSEventTypeKeyDown,6,shortcut,true)&&paused);
        assert(key(NSEventTypeKeyDown,6,shortcut));check(2,0);
        assert(!paused&&key(NSEventTypeKeyDown,2,0,true));
        // Only the full shortcut mutes in desktop mode. F8 alone belongs to the other computer.
        static int micChanges=0;
        onMicChanged=[](NSWindow*){ ++micChanges; };
        assert(key(NSEventTypeKeyDown,100,shortcut));check(2,0);
        assert(!muted&&micChanges==0);
        mic=true;
        assert(key(NSEventTypeKeyDown,100));check(1,0x42);
        assert(key(NSEventTypeKeyUp,100));check(0,0x42);
        assert(!muted);
        assert(key(NSEventTypeKeyDown,100,shortcut));check(2,0);
        assert(muted&&micChanges==1&&[lastToast hasPrefix:@"Microfone desligado"]&&!fakeToastPersistent);
        assert(key(NSEventTypeKeyDown,100,shortcut,true)&&muted);
        assert(key(NSEventTypeKeyDown,100,shortcut));check(2,0);
        assert(!muted&&micChanges==2&&[lastToast hasPrefix:@"Microfone ligado"]);
        mic=false;onMicChanged=nullptr;
        assert(key(NSEventTypeKeyUp,2));
        static int overlayToggles=0;
        onOverlayToggle=[]{++overlayToggles;};
        assert(!overlayVisible&&overlayToggles==0);
        assert(key(NSEventTypeKeyDown,31,shortcut));check(2,0);
        assert(overlayVisible&&overlayToggles==1);
        assert(key(NSEventTypeKeyDown,31,shortcut,true)&&overlayVisible&&overlayToggles==1);
        assert(key(NSEventTypeKeyDown,31,shortcut));check(2,0);
        assert(!overlayVisible&&overlayToggles==2);
        onOverlayToggle=nullptr;
        static int fullscreenToggles=0;
        onFullscreenToggle=[](NSWindow *){++fullscreenToggles;};
        assert(key(NSEventTypeKeyDown,7,shortcut));check(2,0); // Ctrl+Option+Shift+X
        assert(fullscreenToggles==1);
        assert(key(NSEventTypeKeyDown,7,shortcut,true)&&fullscreenToggles==1);
        assert(key(NSEventTypeKeyDown,3,shortcut));check(2,0); // Ctrl+Option+Shift+F alias
        assert(fullscreenToggles==2);
        assert(key(NSEventTypeKeyDown,3,shortcut,true)&&fullscreenToggles==2);
        onFullscreenToggle=nullptr;
        static int minimizeCalls=0;
        onMinimizeWindow=[](NSWindow *){++minimizeCalls;};
        assert(key(NSEventTypeKeyDown,2,shortcut));check(2,0); // Ctrl+Option+Shift+D
        assert(minimizeCalls==1);
        assert(key(NSEventTypeKeyDown,2,shortcut,true)&&minimizeCalls==1);
        onMinimizeWindow=nullptr;

        // System shortcut capture mode parsing and matrix.
        assert(parseSysShortcutMode(nullptr)==SysShortcutMode::Fullscreen);
        assert(parseSysShortcutMode("never")==SysShortcutMode::Never);
        assert(parseSysShortcutMode("0")==SysShortcutMode::Never);
        assert(parseSysShortcutMode("off")==SysShortcutMode::Never);
        assert(parseSysShortcutMode("fullscreen")==SysShortcutMode::Fullscreen);
        assert(parseSysShortcutMode("always")==SysShortcutMode::Always);
        assert(parseSysShortcutMode("1")==SysShortcutMode::Always);
        assert(parseSysShortcutMode("on")==SysShortcutMode::Always);
        assert(parseSysShortcutMode("bogus")==SysShortcutMode::Fullscreen);

        static bool fakeFullscreen=false;
        isWindowFullscreenFn=[](NSWindow *){return fakeFullscreen;};
        sysShortcutOverrideActive=false;
        sysShortcutMode=SysShortcutMode::Never;
        fakeFullscreen=false;assert(!shouldCaptureSysShortcuts(nil));
        fakeFullscreen=true;assert(!shouldCaptureSysShortcuts(nil));
        sysShortcutMode=SysShortcutMode::Fullscreen;
        fakeFullscreen=false;assert(!shouldCaptureSysShortcuts(nil));
        fakeFullscreen=true;assert(shouldCaptureSysShortcuts(nil));
        sysShortcutMode=SysShortcutMode::Always;
        fakeFullscreen=false;assert(shouldCaptureSysShortcuts(nil));
        paused=true;assert(!shouldCaptureSysShortcuts(nil));
        paused=false;assert(shouldCaptureSysShortcuts(nil));

        // Ctrl+Option+Shift+K toggles system shortcut capture live and emits reset.
        assert(key(NSEventTypeKeyDown,40,shortcut));check(2,0);
        assert(sysShortcutOverrideActive&&!sysShortcutOverrideValue&&!shouldCaptureSysShortcuts(nil));
        assert(key(NSEventTypeKeyDown,40,shortcut,true)); // repeat suppressed
        assert(key(NSEventTypeKeyDown,40,shortcut));check(2,0);
        assert(sysShortcutOverrideActive&&sysShortcutOverrideValue&&shouldCaptureSysShortcuts(nil));

        // System combos delivered through CGEventTap path (fromTap=true).
        // Cmd+Tab
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,55,NSEventModifierFlagCommand|8,false,true));check(1,0xdb);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyDown,48,NSEventModifierFlagCommand|8,false,true));check(1,0x0f);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyUp,48,NSEventModifierFlagCommand|8,false,true));check(0,0x0f);
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,55,0,false,true));check(0,0xdb);
        // Cmd+Space
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,55,NSEventModifierFlagCommand|8,false,true));check(1,0xdb);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyDown,49,NSEventModifierFlagCommand|8,false,true));check(1,0x39);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyUp,49,NSEventModifierFlagCommand|8,false,true));check(0,0x39);
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,55,0,false,true));check(0,0xdb);
        // Ctrl+LeftArrow
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,59,NSEventModifierFlagControl|1,false,true));check(1,0x1d);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyDown,123,NSEventModifierFlagControl|1,false,true));check(1,0xcb);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyUp,123,NSEventModifierFlagControl|1,false,true));check(0,0xcb);
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,59,0,false,true));check(0,0x1d);
        // Option+Tab
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,58,NSEventModifierFlagOption|0x20,false,true));check(1,0x38);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyDown,48,NSEventModifierFlagOption|0x20,false,true));check(1,0x0f);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyUp,48,NSEventModifierFlagOption|0x20,false,true));check(0,0x0f);
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,58,0,false,true));check(0,0x38);
        // ABNT2 '/' (k=94 -> 0x73) and ABNT2 Numpad '.' (k=95 -> 0x7e)
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyDown,94,0,false,true));check(1,0x73);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyUp,94,0,false,true));check(0,0x73);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyDown,95,0,false,true));check(1,0x7e);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyUp,95,0,false,true));check(0,0x7e);

        // Local-monitor fallback releases stuck D (0x20) when Command is released without KeyUp.
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,55,NSEventModifierFlagCommand|8,false,false));check(1,0xdb);
        assert(desktopKeyRaw(nil,DesktopKeyKind::KeyDown,2,NSEventModifierFlagCommand|8,false,false));check(1,0x20);
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,55,0,false,false));check(0,0x20);check(0,0xdb);

        // Generic modifier flag fallback (Bluetooth/virtual keyboard without device-specific 0x08 bit).
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,55,NSEventModifierFlagCommand,false,false));check(1,0xdb);
        assert(desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,55,0,false,false));check(0,0xdb);
        isWindowFullscreenFn=nullptr;

        // Command as Control: the two keys trade what they send, on both sides of the keyboard.
        resetDesktop();check(2,0);
        cmdAsControl=true;
        const struct {int key;NSEventModifierFlags flags;int code;} traded[]={
            {55,NSEventModifierFlagCommand|0x08,0x1d},{54,NSEventModifierFlagCommand|0x10,0x9d},
            {59,NSEventModifierFlagControl|0x01,0xdb},{62,NSEventModifierFlagControl|0x2000,0xdc},
        };
        for(auto &m:traded){
            assert(key(NSEventTypeFlagsChanged,m.key,m.flags));check(1,m.code);
            assert(key(NSEventTypeFlagsChanged,m.key));check(0,m.code);
        }
        // The Command fallback for a missing KeyUp follows the physical key.
        assert(key(NSEventTypeFlagsChanged,55,NSEventModifierFlagCommand|8));check(1,0x1d);
        assert(key(NSEventTypeKeyDown,8,NSEventModifierFlagCommand|8));check(1,0x2e);
        assert(key(NSEventTypeFlagsChanged,55));check(0,0x2e);check(0,0x1d);
        // Focus loss releases everything, and the late release of the key sends nothing.
        assert(key(NSEventTypeFlagsChanged,55,NSEventModifierFlagCommand|8));check(1,0x1d);
        resetDesktop();check(2,0);
        assert(key(NSEventTypeFlagsChanged,55));
        // Stream shortcuts stay on the physical Control: Command there is an ordinary key.
        assert(key(NSEventTypeKeyDown,31,shortcut));check(2,0);
        const bool overlayWas=overlayVisible;
        const auto withCommand=NSEventModifierFlagCommand|NSEventModifierFlagOption|NSEventModifierFlagShift;
        assert(key(NSEventTypeKeyDown,31,withCommand));check(1,0x18);
        assert(overlayVisible==overlayWas);
        assert(key(NSEventTypeKeyUp,31,withCommand));check(0,0x18);
        assert(key(NSEventTypeKeyDown,31,shortcut));check(2,0);
        cmdAsControl=false;

        // Artemis/Moonlight mouse capture parity: decoupled confinement + relativeMode + Ctrl+Alt+Shift+Z/M + clamping.
        setMouseCapturedState(false);
        assocCalls=0; hideCalls=0; toastCalls=0; fakeHideWhenCaptured=true;

        // Desktop (absolute) mode captures mouse (disassociates cursor) and hides OS cursor when host renders cursor.
        relativeMode=false; absolute=true; paused=false;
        setMouseCapturedState(true);
        assert(mouseCaptured && !fakeAssoc && fakeHidden && !grabbed && absolute && assocCalls==1 && hideCalls==1);

        // When CUR1 hostCursorSync is active in Desktop mode, OS cursor is visible (synced shape) while still confined.
        fakeHideWhenCaptured=false;
        syncCapturedCursorHiddenState();
        assert(mouseCaptured && !fakeAssoc && !fakeHidden && !grabbed && absolute);

        // Ctrl+Alt+Shift+M switches orthogonally to Game (Relative) mode WITHOUT dropping capture, hiding OS cursor.
        assert(key(NSEventTypeKeyDown,46,shortcut));check(2,0);
        assert(mouseCaptured && relativeMode && !absolute && grabbed && fakeHidden);
        assert(toastCalls>=1 && !fakeToastPersistent && [lastToast containsString:@"Relativo"]);

        // Ctrl+Alt+Shift+Z releases mouse capture, restores OS cursor, shows persistent toast, and PRESERVES relativeMode!
        assert(key(NSEventTypeKeyDown,6,shortcut));check(2,0);
        assert(paused && !mouseCaptured && fakeAssoc && !fakeHidden && !grabbed);
        assert(relativeMode && !absolute); // relativeMode MUST NOT be overwritten!
        assert(fakeToastPersistent && [lastToast containsString:@"Mouse liberado"]);

        // Repeat Z while paused is suppressed.
        assert(key(NSEventTypeKeyDown,6,shortcut,true));
        assert(paused && !mouseCaptured);

        // Ctrl+Alt+Shift+Z resumes capture in preserved relativeMode with transient toast.
        assert(key(NSEventTypeKeyDown,6,shortcut));check(2,0);
        assert(!paused && mouseCaptured && !fakeAssoc && fakeHidden && relativeMode && grabbed);
        assert(!fakeToastPersistent && [lastToast containsString:@"Mouse capturado"]);

        // Focus loss (resetDesktop) releases capture while preserving relativeMode.
        resetDesktop();check(2,0);
        assert(!mouseCaptured && fakeAssoc && !fakeHidden && !grabbed && relativeMode && !absolute);

        // Recapturing in relative mode keeps the counters: zeroing them reads as a jump back on the host.
        associateMouseFn=[](bool a){ fakeAssoc=a; return true; };
        posX=1234;posY=567;
        setMouseCapturedState(true);
        setMouseCapturedState(false);
        assert(posX==1234&&posY==567);
        setRelativeMouseMode(false,nil);
        setRelativeMouseMode(true,nil);
        assert(posX==0&&posY==0);

        // Only presses set and only releases clear a button. Drags keep whatever is really held.
        swallowMouseUpMask=0;
        const struct {NSEventType down,drag,up;NSInteger number;} drags[]={
            {NSEventTypeLeftMouseDown,NSEventTypeLeftMouseDragged,NSEventTypeLeftMouseUp,0},
            {NSEventTypeRightMouseDown,NSEventTypeRightMouseDragged,NSEventTypeRightMouseUp,1},
            {NSEventTypeOtherMouseDown,NSEventTypeOtherMouseDragged,NSEventTypeOtherMouseUp,2},
        };
        for(auto &d:drags){
            const unsigned bit=1u<<d.number;
            assert(pointerButtons(0,d.down,d.number)==bit);
            assert(pointerButtons(bit,d.drag,d.number)==bit);
            assert(pointerButtons(bit|8,d.drag,d.number)==(bit|8));
            assert(pointerButtons(bit,NSEventTypeMouseMoved,0)==bit);
            assert(pointerButtons(bit,d.up,d.number)==0);
            // The click that captured the mouse never reaches the host, not even while held or dragged.
            swallowMouseUpMask=bit;
            assert(pointerButtons(bit,NSEventTypeApplicationDefined,-1)==0&&pointerButtons(bit,d.drag,d.number)==0);
            assert(pointerButtons(bit,d.down,d.number)==bit&&swallowMouseUpMask==0);
        }
        assert(!localUiOwnsInput(NSDefaultRunLoopMode)&&!localUiOwnsInput(nil));
        assert(localUiOwnsInput(NSEventTrackingRunLoopMode)&&localUiOwnsInput(NSModalPanelRunLoopMode));

        // Virtual cursor clamping & multi-monitor AppKit -> CG coordinate conversion.
        CGRect viewBounds=CGRectMake(0,0,1000,800);
        CGRect letterbox=CGRectMake(0,118.75,1000,562.5);
        assert(CGRectEqualToRect(clampBoundsOrFallback(viewBounds,letterbox),letterbox));
        assert(CGRectEqualToRect(clampBoundsOrFallback(viewBounds,CGRectZero),viewBounds));
        CGPoint cur=CGPointMake(500,400);
        // Large positive deltaX / positive deltaY (downward in Cocoa non-flipped => Y decreases) clamps inside letterbox.
        CGPoint br=advanceVirtualCursor(cur,5000,5000,letterbox,false);
        assert(fabs(br.x-999.5)<0.01 && fabs(br.y-118.75)<0.01);
        // Large negative deltaX / negative deltaY (upward => Y increases) clamps to top-left of letterbox.
        CGPoint tl=advanceVirtualCursor(cur,-5000,-5000,letterbox,false);
        assert(fabs(tl.x-0.0)<0.01 && fabs(tl.y-(118.75+562.5-0.5))<0.01);
        // Negative secondary monitor to the left/above primary 1080p screen preserves signed CG coordinates.
        CGPoint cgNeg=appKitScreenPointToCG(NSMakePoint(-1200, 1280), 1080);
        assert(fabs(cgNeg.x-(-1200.0))<0.01 && fabs(cgNeg.y-(-200.0))<0.01);

        // Reset test hooks cleanly before gamepad tests.
        relativeMode=false; absolute=true; paused=false;
        associateMouseFn=nullptr; cursorHideFn=nullptr; shouldHideOsCursorWhenCapturedFn=nullptr; onToastMessage=nullptr;
        auto pad=[&](unsigned slot,unsigned sequence,bool present,unsigned buttons=0,unsigned left=0){
            uint8_t p[24];assert(read(channel[0],p,24)==24);
            uint32_t seq;memcpy(&seq,p,4);
            assert(ntohl(seq)==sequence&&p[4]==7&&p[5]==slot&&p[6]==present);
            assert((p[7]<<8|p[8])==buttons);
            assert(p[9]==left);
            if(!present)for(int i=7;i<24;i++)assert(!p[i]);
        };
        GCController *a=[GCController controllerWithExtendedGamepad];
        GCController *b=[GCController controllerWithExtendedGamepad];
        GCController *c=[GCController controllerWithExtendedGamepad];
        [a.extendedGamepad.buttonA setValue:1];
        [a.extendedGamepad.buttonB setValue:1];
        double t=100;
        auto update=[&](NSArray<GCController *> *list,bool active){updatePads(list,active,t);};
        auto quiet=[&]{uint8_t p;assert(read(channel[0],&p,1)==-1&&errno==EAGAIN);};
        update(@[a,b],true);pad(0,1,true,0x3000);pad(1,1,true);
        update(@[b,a],true);quiet(); // Nothing changed and no repeat is due.
        t+=.034; // Held controls and the first copies of a neutral state repeat every 33 ms.
        update(@[b,a],true);pad(0,2,true,0x3000);pad(1,2,true);
        [c.extendedGamepad.buttonY setValue:1];
        update(@[b,c],true);pad(0,3,false);pad(0,4,true);quiet();
        // Losing the focus keeps both attached with nothing pressed.
        [b.extendedGamepad.buttonA setValue:1];
        update(@[b,c],true);pad(1,3,true,0x1000);
        update(@[b,c],false);pad(1,4,true);quiet();
        for(unsigned n=0;n<3;n++){t+=.034;update(@[b,c],false);pad(0,5+n,true);pad(1,5+n,true);}
        t+=.5;update(@[b,c],false);quiet();
        t+=.51;update(@[b,c],false);pad(0,8,true);pad(1,8,true);
        // Back in focus, A is ignored until it is released once.
        update(@[b,c],true);quiet();
        [b.extendedGamepad.buttonA setValue:0];update(@[b,c],true);quiet();
        [b.extendedGamepad.buttonA setValue:1];update(@[b,c],true);pad(1,9,true,0x1000);
        // Unplugging is repeated three times and then the slot goes silent.
        update(@[],true);pad(0,9,false);pad(1,10,false);
        for(unsigned n=0;n<3;n++){t+=.034;update(@[],true);pad(0,10+n,false);pad(1,11+n,false);}
        t+=5;update(@[],true);quiet();
        update(@[a],true);pad(0,13,true);
        [a.extendedGamepad.buttonA setValue:0];
        [a.extendedGamepad.buttonB setValue:0];
        update(@[a],true);quiet();
        [a.extendedGamepad.buttonA setValue:1];
        [a.extendedGamepad.buttonB setValue:1];
        [a.extendedGamepad.leftTrigger setValue:1];
        update(@[a],true);pad(0,14,true,0x3000,255);
        // Analog movement alone is grouped in 4 ms. A button does not wait for it.
        t+=.001;[a.extendedGamepad.leftTrigger setValue:.2];
        update(@[a],true);quiet();
        assert(fabs(padCadence[0].wake-(t+.003))<1e-6);
        t+=.003;update(@[a],true);pad(0,15,true,0x3000,51);
        t+=.001;[a.extendedGamepad.leftTrigger setValue:1];[a.extendedGamepad.buttonB setValue:0];
        update(@[a],true);pad(0,16,true,0x1000,255);
        update(@[a],false);pad(0,17,true);
        update(@[a],true);quiet();
        [a.extendedGamepad.buttonA setValue:0];update(@[a],true);quiet();
        [a.extendedGamepad.buttonA setValue:1];update(@[a],true);pad(0,18,true,0x1000);
        t+=.01;[a.extendedGamepad.leftTrigger setValue:0];update(@[a],true);quiet();
        [a.extendedGamepad.leftTrigger setValue:1];update(@[a],true);pad(0,19,true,0x1000,255);
        auto simple=[](GCController *controller,int keys,int buttons){
            uint8_t packet[24]={};
            packet[5]=1;packet[15]=1; // Independent physical W and mouse button.
            simplePad(controller.extendedGamepad,packet);
            assert(packet[5]==keys&&packet[15]==buttons);
        };
        [a.extendedGamepad.buttonX setValue:1];
        simple(a,49,3);
        simplePad(nil,nullptr);
        simple(a,1,1);
        [a.extendedGamepad.buttonX setValue:0];simple(a,1,1);
        [a.extendedGamepad.buttonX setValue:1];simple(a,33,1);
        [a.extendedGamepad.leftTrigger setValue:0];simple(a,33,1);
        [a.extendedGamepad.leftTrigger setValue:1];simple(a,33,3);
        simple(c,1,1);
        [c.extendedGamepad.buttonY setValue:0];simple(c,1,1);
        [c.extendedGamepad.buttonY setValue:1];simple(c,65,1);
        // Relative motion keeps fractions and empties in steps the host takes.
        {
            uint32_t seq=0;
            auto moved=[&](int32_t x,int32_t y){
                uint8_t p[24];assert(read(channel[0],p,24)==24);
                uint32_t wx,wy;memcpy(&wx,p+6,4);memcpy(&wy,p+10,4);
                assert(p[4]==10&&p[15]==1&&int32_t(ntohl(wx))==x&&int32_t(ntohl(wy))==y);
            };
            auto send=[&](bool moving){
                uint8_t p[24]={};p[4]=10;p[15]=1;
                reportPointer(p,seq,moving);
            };
            posX=posY=0;clearMouseOwed();
            mouseOwed[0]=.4;mouseOwed[1]=-.4;send(true);moved(0,0);quiet();
            mouseOwed[0]+=.4;mouseOwed[1]-=.4;send(true);moved(0,0);
            mouseOwed[0]+=.4;mouseOwed[1]-=.4;send(true);moved(1,-1);quiet();
            posX=posY=0;clearMouseOwed();
            mouseOwed[0]=1100;mouseOwed[1]=-3;send(true);
            moved(512,-3);moved(1024,-3);moved(1100,-3);quiet();
            posX=posY=0;mouseOwed[0]=-9000;send(true);
            for(int i=1;i<=8;i++)moved(-512*i,0);
            quiet();assert(seq==14&&mouseOwed[0]==0);
            mouseOwed[0]=700;send(false);moved(-4096,0);quiet();assert(mouseOwed[0]==0);
            mouseOwed[0]=.9;setRelativeMouseMode(true,nil);assert(mouseOwed[0]==0);
            mouseOwed[1]=.9;setMouseCapturedState(false);assert(mouseOwed[1]==0);
            const CGVector usual=CGVectorMake(3,4),plain=CGVectorMake(1,0),none=CGVectorMake(0,0);
            assert(mouseMotion(false,usual,plain).dx==3);
            assert(mouseMotion(true,usual,plain).dx==1&&mouseMotion(true,usual,plain).dy==0);
            assert(mouseMotion(true,usual,none).dx==3&&mouseMotion(true,usual,none).dy==4);
        }
        // A slow notch of a common wheel is one whole step. A trackpad keeps its fractions.
        {
            auto turned=[&](double lines,bool precise){
                CGEventRef event=CGEventCreateScrollWheelEvent(nullptr,
                    precise?kCGScrollEventUnitPixel:kCGScrollEventUnitLine,1,1);
                CGEventSetDoubleValueField(event,precise?kCGScrollWheelEventPointDeltaAxis1:
                    kCGScrollWheelEventFixedPtDeltaAxis1,lines);
                NSEvent *e=[NSEvent eventWithCGEvent:event];CFRelease(event);
                assert(bool(e.hasPreciseScrollingDeltas)==precise&&fabs(e.scrollingDeltaY-lines)<.01);
                hasLastScrollSent=false;wheel(e);
                uint8_t p[24];assert(read(channel[0],p,24)==24&&p[4]==17);
                return int(int16_t(p[5]<<8|p[6]));
            };
            assert(turned(.1,false)==120&&turned(-.1,false)==-120);
            assert(turned(1,false)==120&&turned(-2.4,false)==-360);
            assert(turned(4,true)==12);
            assert(wheelSteps(0,false)==0);
        }
        // Exercise non-blocking AsyncInputWriter batching & ordered delivery.
        startAsyncInputWriter();
        for (int i = 0; i < 8; ++i) {
            uint8_t pkt[24] = {};
            pkt[4] = 16;
            pkt[5] = 1;
            pkt[6] = uint8_t(0x10 + i);
            report(pkt);
        }
        stopAsyncInputWriter();
        for (int i = 0; i < 8; ++i) {
            uint8_t p[24];
            assert(read(channel[0], p, 24) == 24);
            assert(p[4] == 16 && p[5] == 1 && p[6] == uint8_t(0x10 + i));
        }

        close(channel[1]);close(STDOUT_FILENO);
        uint8_t leftover;assert(read(channel[0],&leftover,1)==0);
    }
}
