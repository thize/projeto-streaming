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
        updatePads(@[a,b],true);pad(0,1,true,0x3000);pad(1,1,true);
        updatePads(@[b,a],true);pad(0,2,true,0x3000);pad(1,2,true);
        [c.extendedGamepad.buttonY setValue:1];
        updatePads(@[b,c],true);pad(0,3,false);pad(0,4,true);pad(1,3,true);
        updatePads(@[b,c],false);pad(0,5,false);pad(1,4,false);
        updatePads(@[b,c],false);
        updatePads(@[b],true);pad(1,5,true);
        updatePads(@[],true);pad(1,6,false);
        updatePads(@[a],true);pad(0,6,true);
        [a.extendedGamepad.buttonA setValue:0];
        [a.extendedGamepad.buttonB setValue:0];
        updatePads(@[a],true);pad(0,7,true);
        [a.extendedGamepad.buttonA setValue:1];
        [a.extendedGamepad.buttonB setValue:1];
        [a.extendedGamepad.leftTrigger setValue:1];
        updatePads(@[a],true);pad(0,8,true,0x3000,255);
        updatePads(@[a],false);pad(0,9,false);
        updatePads(@[a],true);pad(0,10,true);
        [a.extendedGamepad.buttonA setValue:0];
        updatePads(@[a],true);pad(0,11,true);
        [a.extendedGamepad.buttonA setValue:1];
        updatePads(@[a],true);pad(0,12,true,0x1000);
        [a.extendedGamepad.leftTrigger setValue:0];
        updatePads(@[a],true);pad(0,13,true,0x1000);
        [a.extendedGamepad.leftTrigger setValue:1];
        updatePads(@[a],true);pad(0,14,true,0x1000,255);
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
        close(channel[1]);close(STDOUT_FILENO);
        uint8_t leftover;assert(read(channel[0],&leftover,1)==0);
    }
}
