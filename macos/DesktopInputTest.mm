// Synthetic events only. No OS injection or access to a paired computer.
#import <Cocoa/Cocoa.h>
#import <GameController/GameController.h>
#include <arpa/inet.h>
#include <cassert>
#include <fcntl.h>
#include <iterator>
#include <random>
#include <unistd.h>
static bool emitInput=true,absolute=true,mic=false,muted=false;
static uint32_t posX,posY;
static bool enabledFlag(const char*){return false;}
#include "DesktopInput.h"
// What reaches the other computer: a code going down is positive, going up is negative.
using Sent=std::vector<int>;
static constexpr int kReset=0x200,kAlive=0x300,F24=0x76;
static constexpr int lockState(int mask,int values){return 0x400|mask<<4|values;}
enum {CmdR=54,CmdL=55,ShiftL=56,OptL=58,CtrlL=59,ShiftR=60,OptR=61,CtrlR=62,
      Tab=48,Backspace=51,Esc=53,Del=117,Left=123,Right=124,Down=125,Up=126,A=0,C=8};
// The keyboard of this Mac in front of desktopKeyRaw, and the keys the other computer has down.
struct Keyboard {
    int fd;
    bool tap=true;
    bool down[128]={},host[256]={};
    // Alt went down and nothing followed it: letting go of it opens the menu of the window.
    bool loneAlt=false,menu=false;
    // The Control of each Command (left, right), known since the last reset, went down and no key
    // followed it or the last Shift: a trade that lets go of it makes a gesture of Windows. The
    // right Control of an Option makes one only with Shift down.
    bool known[2]={},fromCommand[2]={},loneControl[2]={},gesture=false;
    static bool isModifier(int code){
        for(int m:{0x1d,0x9d,0x2a,0x36,0x38,0xb8,0xdb,0xdc})if(code==m)return true;
        return false;
    }
    uint64_t flags() const {
        static constexpr uint64_t bits[]={NSEventModifierFlagCommand|0x10,NSEventModifierFlagCommand|8,
            NSEventModifierFlagShift|2,0,NSEventModifierFlagOption|0x20,NSEventModifierFlagControl|1,
            NSEventModifierFlagShift|4,NSEventModifierFlagOption|0x40,NSEventModifierFlagControl|0x2000};
        uint64_t f=0;
        for(int i=0;i<9;i++)if(down[54+i])f|=bits[i];
        return f;
    }
    Sent read(){
        Sent out;
        uint8_t p[24];
        while(::read(fd,p,24)==24){
            assert(p[4]==16);
            const int code=p[6];
            switch(p[5]){
                case 0:
                    out.push_back(-code);host[code]=false;
                    if(code==0x38||code==0xb8){menu|=loneAlt;loneAlt=false;}
                    if(code==0x1d||code==0x9d){
                        const int side=code==0x9d;
                        // With Command still down here, it was not the person who let go.
                        gesture|=loneControl[side]&&(fromCommand[side]?down[side?CmdR:CmdL]:
                            cmdAsControl&&side&&(host[0x2a]||host[0x36]));
                        fromCommand[side]=false;
                    }
                    break;
                case 1:
                    out.push_back(code);host[code]=true;
                    loneAlt=(code==0x38||code==0xb8)&&!host[0x1d]&&!host[0x9d];
                    if(code==0x1d||code==0x9d){
                        const int side=code==0x9d;
                        fromCommand[side]=cmdAsControl&&known[side];
                        loneControl[side]=true;
                    }
                    if(code==0x2a||code==0x36)loneControl[0]=loneControl[1]=true;
                    if(!isModifier(code))loneControl[0]=loneControl[1]=false;
                    break;
                case 2:out.push_back(kReset);memset(host,0,sizeof host);loneAlt=known[0]=known[1]=false;break;
                case 3:out.push_back(kAlive);break;
                default:assert(p[5]==4);out.push_back(lockState(code,p[7]));
            }
        }
        return out;
    }
    void event(int k,bool isDown,bool repeat=false){
        down[k]=isDown;
        if(k==CmdL||k==CmdR)known[k==CmdR]=isDown;
        const DesktopKeyKind kind=k>=54&&k<=62?DesktopKeyKind::FlagsChanged:
            isDown?DesktopKeyKind::KeyDown:DesktopKeyKind::KeyUp;
        desktopKeyRaw(nil,kind,k,flags(),repeat,tap);
    }
    void sent(const Sent &expected){
        const Sent got=read();
        if(got!=expected){
            for(int c:got)fprintf(stderr,"%s%#x ",c<0?"-":"",abs(c));
            fprintf(stderr,"\n");
        }
        assert(got==expected&&!gesture);
    }
    void press(int k,const Sent &expected){event(k,true);sent(expected);}
    void again(int k,const Sent &expected){event(k,true,true);sent(expected);}
    void lift(int k,const Sent &expected){event(k,false);sent(expected);}
    // What goes before a click or a turn of the wheel.
    void point(const Sent &expected){endTextGesture();sent(expected);}
    bool clear() const {for(bool h:host)if(h)return false;return true;}
};
// The way keys were sent before the gestures existed.
struct PlainKeys {
    bool keys[128]={},chord[128]={},mods[9]={};
    Sent out;
    void event(int k,bool down,bool repeat,uint64_t flags,bool tap){
        const uint8_t scan=keyScan(k);
        if(k>=54&&k<=62){
            down=modifierFlagIsDown(k,flags);
            if(down==mods[k-54])return;
            mods[k-54]=down;
            if(!tap&&(k==54||k==55)&&!down)for(int i=0;i<128;i++){
                if(!chord[i])continue;
                chord[i]=false;
                if(!keys[i])continue;
                keys[i]=false;
                bool shared=false;
                for(int j=0;j<128;j++)shared|=keys[j]&&pcScan[j]==pcScan[i];
                if(!shared)out.push_back(-pcScan[i]);
            }
        }else{
            if((!down||repeat)&&!keys[k])return;
            keys[k]=down;
            if(!tap){
                if(down&&(flags&NSEventModifierFlagCommand))chord[k]=true;
                else if(!down)chord[k]=false;
            }
            for(int i=0;i<128;i++)if(i!=k&&keys[i]&&pcScan[i]==scan)return;
        }
        out.push_back(down?scan:-scan);
    }
};
static void testMacShortcuts(int fd){
    Keyboard mac{fd};
    cmdAsControl=macShortcuts=true;relativeMode=false;paused=false;
    // Every gesture, on both sides of the keyboard, with and without either Shift.
    const struct {bool command;int key,code;bool control;} gestures[]={
        {true,Left,0xc7,false},{true,Right,0xcf,false},{true,Up,0xc7,true},{true,Down,0xcf,true},
        {false,Left,0xcb,true},{false,Right,0xcd,true},{false,Up,0xc8,true},{false,Down,0xd0,true},
        {false,Backspace,0x0e,true},{false,Del,0xd3,true},
    };
    for(bool tap:{true,false})for(auto &g:gestures)for(bool right:{false,true})for(int shift:{0,int(ShiftL),int(ShiftR)}){
        mac.tap=tap;
        const int mod=g.command?(right?CmdR:CmdL):(right?OptR:OptL);
        const int own=g.command?(right?0x9d:0x1d):(right?0xb8:0x38),shiftCode=shift==ShiftL?0x2a:0x36;
        // Control replaces Alt before Alt goes up. Command already is Control, and Home drops it.
        const Sent trade=g.command?(g.control?Sent{g.code}:Sent{F24,-F24,-own,g.code}):Sent{0x9d,-own,g.code};
        const Sent after=g.command?(g.control?Sent{-own}:Sent{}):shift?Sent{F24,-F24,-0x9d}:Sent{-0x9d};
        for(bool keyFirst:{true,false}){
            mac.press(mod,{own});
            if(shift)mac.press(shift,{shiftCode});
            mac.press(g.key,trade);
            for(int i=0;i<3;i++){mac.again(g.key,{g.code});}
            if(keyFirst){
                mac.lift(g.key,{-g.code});
                mac.press(g.key,{g.code}); // The next one finds the trade in place.
                mac.lift(g.key,{-g.code});
                mac.lift(mod,after);
            }else if(g.command&&!tap){ // Its KeyUp may never come.
                mac.lift(mod,g.control?Sent{-g.code,-own}:Sent{-g.code});
                mac.lift(g.key,{});
            }else{
                mac.lift(mod,after);
                mac.again(g.key,{g.code});
                mac.lift(g.key,{-g.code});
            }
            if(shift)mac.lift(shift,{-shiftCode});
            assert(mac.clear()&&!mac.menu);
        }
    }
    mac.tap=true;
    // Another key gets the modifier back first, and Option then lets go of Alt after a letter.
    mac.press(OptL,{0x38});mac.press(Left,{0x9d,-0x38,0xcb});mac.lift(Left,{-0xcb});
    mac.press(A,{-0x9d,0x38,0x1e});mac.lift(A,{-0x1e});
    mac.press(Backspace,{0x9d,-0x38,0x0e});mac.lift(Backspace,{-0x0e});
    mac.lift(OptL,{-0x9d});
    // A Shift that comes after the arrow would change the layout when the right Control goes up.
    mac.press(OptL,{0x38});mac.press(Left,{0x9d,-0x38,0xcb});mac.lift(Left,{-0xcb});
    mac.press(ShiftL,{0x2a});mac.press(A,{F24,-F24,-0x9d,0x38,0x1e});mac.lift(A,{-0x1e});
    mac.lift(ShiftL,{-0x2a});mac.lift(OptL,{-0x38});
    // The right Option still types characters as AltGr.
    mac.press(OptR,{0xb8});mac.press(A,{0x1e});mac.lift(A,{-0x1e});mac.lift(OptR,{-0xb8});
    mac.press(CmdL,{0x1d});mac.press(Left,{F24,-F24,-0x1d,0xc7});mac.lift(Left,{-0xc7});
    mac.press(C,{0x1d,0x2e});mac.lift(C,{-0x2e});
    mac.press(Right,{F24,-F24,-0x1d,0xcf});mac.press(Up,{0x1d,0xc7});
    mac.lift(Right,{-0xcf});mac.lift(Up,{-0xc7});mac.lift(CmdL,{-0x1d});
    // The second Option or Command changes nothing, and the last one lets go.
    mac.press(OptL,{0x38});mac.press(Left,{0x9d,-0x38,0xcb});mac.press(OptR,{});
    mac.lift(OptL,{});mac.lift(OptR,{-0x9d});mac.lift(Left,{-0xcb});
    // One neutral key for each trade, even with both Commands to let go of.
    mac.press(CmdL,{0x1d});mac.press(CmdR,{0x9d});mac.press(Left,{F24,-F24,-0x9d,-0x1d,0xc7});
    mac.press(Tab,{0x38,0x0f});mac.lift(Tab,{-0x0f});mac.lift(Left,{-0xc7});
    mac.lift(CmdL,{});mac.lift(CmdR,{-0x38});
    // An arrow already down when Option comes goes on by words. With Command it stays an arrow.
    mac.press(Left,{0xcb});mac.press(OptL,{0x38});mac.again(Left,{0x9d,-0x38,0xcb});
    mac.lift(OptL,{-0x9d});mac.press(CmdL,{0x1d});mac.again(Left,{0xcb});
    mac.lift(CmdL,{-0x1d});mac.lift(Left,{-0xcb});
    // A click after a gesture is an ordinary one, and the next key goes on from there.
    mac.press(OptL,{0x38});mac.point({});mac.press(Left,{0x9d,-0x38,0xcb});mac.point({-0x9d});mac.point({});
    mac.again(Left,{0x9d,0xcb});mac.lift(Left,{-0xcb});mac.point({-0x9d});
    mac.press(A,{0x38,0x1e});mac.point({});mac.lift(A,{-0x1e});
    mac.press(Left,{0x9d,-0x38,0xcb});mac.lift(Left,{-0xcb});mac.press(ShiftL,{0x2a});mac.point({F24,-F24,-0x9d});
    mac.lift(OptL,{});mac.lift(ShiftL,{-0x2a});
    mac.press(CmdL,{0x1d});mac.press(Left,{F24,-F24,-0x1d,0xc7});mac.lift(Left,{-0xc7});mac.point({0x1d});mac.point({});
    mac.press(Right,{F24,-F24,-0x1d,0xcf});mac.lift(Right,{-0xcf});mac.point({0x1d});mac.lift(CmdL,{-0x1d});
    // In the list of windows it picks one, with Alt still down.
    mac.press(CmdL,{0x1d});mac.press(Tab,{F24,-F24,-0x1d,0x38,0x0f});mac.lift(Tab,{-0x0f});mac.point({});mac.lift(CmdL,{-0x38});
    // Both equals share a code, so the second sends nothing. It must not bring Alt back alone.
    mac.press(24,{0x0d});mac.press(OptL,{0x38});mac.press(Left,{0x9d,-0x38,0xcb});mac.lift(Left,{-0xcb});
    mac.press(81,{});mac.lift(OptL,{-0x9d});mac.lift(24,{});mac.lift(81,{-0x0d});
    // With Control, or Option and Command together, there is no gesture.
    mac.press(CtrlL,{0xdb});mac.press(OptL,{0x38});mac.press(Left,{0xcb});mac.lift(Left,{-0xcb});
    mac.lift(CtrlL,{-0xdb});mac.lift(OptL,{-0x38});
    mac.press(OptL,{0x38});mac.press(Left,{0x9d,-0x38,0xcb});mac.press(CmdL,{-0x9d,0x38,0x1d});
    mac.lift(Left,{-0xcb});mac.press(Left,{0xcb});mac.lift(Left,{-0xcb});
    mac.lift(OptL,{-0x38});mac.press(Left,{F24,-F24,-0x1d,0xc7});mac.press(OptL,{0x1d,0x38});
    mac.lift(OptL,{-0x38});mac.lift(CmdL,{-0x1d});mac.lift(Left,{-0xc7});
    // The rest of Command stays as it was.
    mac.press(CmdL,{0x1d});
    for(int k:{51,12,49,33,30,4,46}){mac.press(k,{pcScan[k]});mac.lift(k,{-pcScan[k]});}
    mac.lift(CmdL,{-0x1d});
    // The key that opens a line and the one that opens the text share a code, and AppKit may drop
    // the KeyUp of the first.
    mac.tap=false;
    mac.press(CmdL,{0x1d});mac.press(Up,{0xc7});mac.press(Left,{F24,-F24,-0x1d,0xc7});
    mac.press(OptL,{0x1d,0x38});mac.press(Left,{0xcb});mac.lift(OptL,{-0x38});
    mac.lift(CmdL,{-0xcb,-0xc7,-0x1d});mac.down[Up]=mac.down[Left]=false;
    mac.tap=true;
    assert(mac.clear());

    // Command+Tab keeps Alt down until Command goes up, and what comes meanwhile acts on the list.
    for(bool right:{false,true}){
        const int mod=right?CmdR:CmdL,own=right?0x9d:0x1d;
        mac.press(mod,{own});
        mac.press(Tab,{F24,-F24,-own,0x38,0x0f});mac.lift(Tab,{-0x0f});
        mac.press(Tab,{0x0f});mac.again(Tab,{0x0f});mac.lift(Tab,{-0x0f});
        mac.press(ShiftL,{0x2a});mac.press(Tab,{0x0f});mac.lift(Tab,{-0x0f});mac.lift(ShiftL,{-0x2a});
        mac.press(Left,{0xcb});mac.lift(Left,{-0xcb});mac.press(Down,{0xd0});mac.lift(Down,{-0xd0});
        mac.lift(mod,{-0x38});
        // Tab still down when Command goes up.
        mac.press(ShiftR,{0x36});mac.press(mod,{own});mac.press(Tab,{F24,-F24,-own,0x38,0x0f});
        mac.lift(mod,{-0x38});mac.lift(Tab,{-0x0f});mac.lift(ShiftR,{-0x36});
        // Esc closes the list: an arrow with Alt would then turn the page of a browser.
        mac.press(mod,{own});mac.press(Tab,{F24,-F24,-own,0x38,0x0f});mac.lift(Tab,{-0x0f});
        mac.press(Esc,{0x01});mac.again(Esc,{});mac.lift(Esc,{-0x01});
        mac.press(Tab,{0x0f});mac.lift(Tab,{-0x0f});mac.press(Esc,{0x01});mac.lift(Esc,{-0x01});
        mac.press(Left,{-0x38,0xc7});mac.lift(Left,{-0xc7});
        mac.press(Tab,{0x38,0x0f});mac.lift(Tab,{-0x0f});
        mac.press(C,{-0x38,own,0x2e});mac.lift(C,{-0x2e});mac.lift(mod,{-own});
        assert(mac.clear()&&!mac.menu);
    }
    // Without the tap the Tabs come with no KeyUp.
    mac.tap=false;
    mac.press(CmdL,{0x1d});mac.press(Tab,{F24,-F24,-0x1d,0x38,0x0f});mac.press(Tab,{0x0f});mac.press(Tab,{0x0f});
    mac.lift(CmdL,{-0x0f,-0x38});mac.down[Tab]=false;
    mac.tap=true;
    // Losing the focus lets go of everything, and what was held here is forgotten.
    mac.press(CmdL,{0x1d});mac.press(Tab,{F24,-F24,-0x1d,0x38,0x0f});
    resetDesktop();mac.sent({kReset});
    mac.event(Tab,true,true);mac.event(Tab,false);mac.event(CmdL,false);mac.sent({});
    mac.press(OptL,{0x38});mac.press(Left,{0x9d,-0x38,0xcb});
    resetDesktop();mac.sent({kReset});
    mac.event(Left,false);mac.event(OptL,false);mac.sent({});
    mac.press(Left,{0xcb});mac.lift(Left,{-0xcb});

    // A game takes over in the middle. The next beat lets go of what was traded.
    static bool held=false;
    hostHoldsPointerFn=[]{return held;};
    for(bool relative:{false,true}){
        auto game=[&](bool on){(relative?relativeMode:held)=on;keyReport(3);};
        mac.press(OptL,{0x38});mac.press(Left,{0x9d,-0x38,0xcb});
        game(true);mac.sent({-0x9d,kAlive});keyReport(3);mac.sent({kAlive});
        mac.lift(Left,{-0xcb});
        mac.press(A,{0x38,0x1e});mac.press(Left,{0xcb});mac.lift(Left,{-0xcb});mac.lift(A,{-0x1e});
        mac.lift(OptL,{-0x38});
        game(false);mac.sent({kAlive});
        mac.press(CmdL,{0x1d});mac.press(Left,{F24,-F24,-0x1d,0xc7});
        game(true);mac.sent({-0xc7,kAlive});
        mac.event(Left,true,true);mac.event(Left,false);mac.event(CmdL,false);mac.sent({});
        game(false);mac.sent({kAlive});
        mac.press(CmdL,{0x1d});mac.press(Tab,{F24,-F24,-0x1d,0x38,0x0f});
        (relative?relativeMode:held)=true; // The key comes before the beat.
        mac.lift(Tab,{-0x38,-0x0f});mac.press(Tab,{0x1d,0x0f});mac.lift(Tab,{-0x0f});
        game(false);mac.sent({kAlive});
        mac.press(Tab,{F24,-F24,-0x1d,0x38,0x0f});mac.lift(Tab,{-0x0f});mac.lift(CmdL,{-0x38});
        assert(mac.clear()&&!mac.menu);
    }
    hostHoldsPointerFn=nullptr;

    // Whatever is typed, nothing stays down once every key is up here, and no Alt opens a menu
    // that a lone Option would not. With the gestures off, the bytes are those of before.
    std::mt19937 dice(20260418);
    const int keys[]={CmdL,CmdR,OptL,OptR,CtrlL,ShiftL,ShiftR,Left,Right,Up,Down,Tab,Esc,Backspace,Del,
                      A,C,24,81,115,119,82};
    hostHoldsPointerFn=[]{return held;};
    for(int round=0;round<240;round++){
        const int setup=round%6;
        mac=Keyboard{fd};
        mac.tap=round/6%2;
        cmdAsControl=setup!=1&&setup!=2;macShortcuts=setup!=2&&setup!=3;relativeMode=setup==4;held=false;
        const bool plain=setup>=1&&setup<=4;
        PlainKeys before;
        bool dropped[128]={};
        bool loneOption=false; // the last key to send anything
        for(int step=0;step<400;step++){
            const int k=keys[dice()%std::size(keys)];
            const bool modifier=k>=54&&k<=62;
            if(!plain&&dice()%60==0){held=!held;if(dice()%2)keyReport(3);mac.read();}
            if(!plain&&dice()%200==0){resetDesktop();mac.read();}
            if(!plain&&dice()%40==0){
                endTextGesture();mac.read();
                assert(!mac.gesture&&(!mac.host[0x9d]||mac.down[CmdR]));
            }
            const bool repeat=mac.down[k]&&!modifier&&dice()%3==0;
            // AppKit drops the KeyUp of a key pressed with Command while Command is held.
            const bool command=mac.down[CmdL]||mac.down[CmdR];
            if(!mac.down[k]||repeat){
                dropped[k]=!modifier&&command;
                mac.event(k,true,repeat);
            }else if(!mac.tap&&command&&dropped[k]&&dice()%2){
                mac.down[k]=false;
                continue;
            }else mac.event(k,false);
            if(plain)before.event(k,mac.down[k],repeat,mac.flags(),mac.tap);
            const Sent got=mac.read();
            assert(!plain||got==before.out);
            before.out.clear();
            assert(!mac.gesture);
            assert(plain||!mac.menu||loneOption);
            if(mac.down[k]&&!got.empty())loneOption=k==OptL||k==OptR;
            mac.menu=false;
        }
        for(int k=0;k<128;k++)if(mac.down[k])mac.event(k,false);
        mac.read();
        assert(mac.clear());
    }
    hostHoldsPointerFn=nullptr;relativeMode=false;
    cmdAsControl=macShortcuts=false;
    keyReport(2);mac.sent({kReset});
}
// The lock keys take the state of this Mac, where the other computer understands it.
static void testLocks(int fd){
    Keyboard mac{fd};
    static bool caps=true,focused=true;
    capsLockFn=[]{return caps;};
    keyboardFocusedFn=[]{return focused;};
    desktopInput=true;paused=false;hostTraits={};
    auto capsKey=[&](bool on){
        return desktopKeyRaw(nil,DesktopKeyKind::FlagsChanged,57,on?NSEventModifierFlagCapsLock:0,false,true);
    };
    // An older computer gets the key itself, and nothing else.
    syncCapsLock();mac.sent({});
    assert(capsKey(true));mac.sent({0x3a,-0x3a});
    mac.press(82,{0x52});mac.lift(82,{-0x52});
    setPausedState(nil,true,false);setPausedState(nil,false,false);mac.sent({});
    // The computer introduces itself, the window gets the focus, the pause ends and the key is pressed.
    hostTraits.known=hostTraits.syncsLocks=true;
    syncCapsLock();mac.sent({lockState(1,1)});
    caps=false;syncCapsLock();mac.sent({lockState(1,0)});
    assert(capsKey(true));mac.sent({lockState(1,1)});
    assert(capsKey(false));mac.sent({lockState(1,0)});
    caps=true;
    setPausedState(nil,true,false);syncCapsLock();assert(!capsKey(true));mac.sent({});
    setPausedState(nil,false,false);mac.sent({lockState(1,1)});
    focused=false;syncCapsLock();mac.sent({});focused=true;
    desktopInput=false;syncCapsLock();mac.sent({});desktopInput=true;
    // Num Lock goes on before each number of the keypad, and only there.
    for(int k:{65,82,83,84,85,86,87,88,89,91,92}){
        mac.press(k,{lockState(2,2),pcScan[k]});
        mac.again(k,{pcScan[k]});
        mac.lift(k,{-pcScan[k]});
    }
    for(int k:{67,69,75,76,78,81,90,18,115}){mac.press(k,{pcScan[k]});mac.lift(k,{-pcScan[k]});}
    setMouseCapturedState(false);
    capsLockFn=keyboardFocusedFn=nullptr;desktopInput=false;hostTraits={};
}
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
        testMacShortcuts(channel[0]);
        testLocks(channel[0]);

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

        // Where the system can keep its pointer inside the image, only relative mode takes it away.
        static bool wantsRelative=false;
        canConfinePointerFn=[]{ return true; };
        autoWantsRelativeFn=[]{ return wantsRelative; };
        setRelativeMouseMode(false,nil);
        setMouseCapturedState(true);
        assert(mouseCaptured&&fakeAssoc&&pointerIsNative());
        followHostPointer(nil);assert(!relativeMode);
        wantsRelative=true;
        followHostPointer(nil);assert(!relativeMode); // not in automatic mode
        autoMouse=autoOffered=true;
        followHostPointer(nil);
        assert(relativeMode&&!absolute&&grabbed&&!fakeAssoc&&!pointerIsNative());
        // The shortcut fixes the other mode, and the next one goes back to following.
        toggleMouseMode(nil);
        assert(!autoMouse&&!relativeMode&&fakeAssoc);
        followHostPointer(nil);assert(!relativeMode);
        toggleMouseMode(nil);
        assert(autoMouse&&relativeMode&&[lastToast containsString:@"Automático"]);
        wantsRelative=false;
        followHostPointer(nil);assert(!relativeMode&&absolute&&fakeAssoc&&mouseCaptured);
        setMouseCapturedState(false);
        assert(fakeAssoc&&!mouseCaptured);
        autoMouse=autoOffered=false;canConfinePointerFn=nullptr;autoWantsRelativeFn=nullptr;

        // The distance of a warp comes in the next event only.
        warpedBy=CGVectorMake(71,-10);
        CGVector afterWarp=mouseDelta(78,-7);
        assert(afterWarp.dx==7&&afterWarp.dy==3);
        afterWarp=mouseDelta(7,3);
        assert(afterWarp.dx==7&&afterWarp.dy==3);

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
        // Units of the wheel for each point, so the content follows the fingers.
        {
            auto near=[](double a,double b){return fabs(a-b)<1e-9;};
            ScrollPlace p;
            p.hostWidth=3024;p.imageWidth=1512;p.imageHeight=945; // two pixels there for each point here
            for(double scale:{1.0,1.25,1.5,2.0}){
                p.scale=scale;
                assert(near(wheelRate(p).vertical,2.4/scale)&&near(wheelRate(p).horizontal,2.4/scale));
            }
            p.scale=1;
            for(double lines:{1.0,3.0,5.0}){p.lines=lines;assert(near(wheelRate(p).vertical,7.2/lines)&&near(wheelRate(p).horizontal,2.4));}
            p.chars=1;assert(near(wheelRate(p).horizontal,7.2));
            // A whole page for each notch: the height of the image is one notch.
            p.pages=true;assert(near(wheelRate(p).vertical*945,120)&&near(wheelRate(p).horizontal,7.2));
            assert(near(wheelRate({}).vertical,1.2)); // no image yet
            const double scales[][2]={{32,1},{40,1.25},{48,1.5},{56,1.75},{64,2},{80,2.5},{96,3},{36,1},{128,1}};
            for(auto &s:scales)assert(scaleFromPointer(s[0],s[0])==s[1]);
            assert(scaleFromPointer(48,32)==1&&scaleFromPointer(0,0)==1);
        }
        // What waits to go: fractions stay, turning back forgets them and nothing is cut.
        {
            int16_t out[2];
            auto total=[&](WheelDebt &d,int axis=0){long sum=0;while(d.take(out))sum+=out[axis];return sum;};
            for(double rate:{.8,1.2,2.4,.37}){
                WheelDebt d;double points=0;long sum=0;
                for(int i=0;i<400;i++){const double step=(i%9)*.35;points+=step;d.glide(0,step,rate,i>300);sum+=total(d);}
                assert(fabs(sum-points*rate)<1);
            }
            WheelDebt d;
            d.glide(0,.9,1,false);assert(!d.take(out));
            d.glide(0,-1,1,false);assert(total(d)==-1&&d.owed[0]==0);
            d.glide(0,3.7,1,false);d.glide(0,-3,1,false);assert(total(d)==0); // whole units still count
            d.glide(0,.9,1,false);d.begin();d.glide(0,.9,1,false);assert(total(d)==0);
            d.clear();
            d.glide(0,5000,2,false);d.glide(1,-3000,1,false);
            assert(d.take(out)&&out[0]==2400&&out[1]==-2400&&d.take(out)&&out[0]==2400&&out[1]==-600);
            assert(total(d)==5200&&d.owed[0]==0);
            // A common wheel: slow is one notch, fast goes as far as on the Mac (40 points for each line).
            auto lines=[&](double n,double rate){d.notches(0,n,rate);return total(d);};
            assert(lines(.1,2.4)==120&&lines(-.1,2.4)==-120&&lines(.1,.4)==120&&lines(0,2.4)==0);
            assert(lines(3,2.4)==240&&lines(10,2.4)==960&&lines(-10,2.4)==-960);   // 288 and 960
            assert(lines(3,1.2)==120&&lines(10,1.2)==480&&lines(200,2.4)==19200);  // 144 and 480
            // In a game every turn is one notch, and so are 40 points of a trackpad.
            d.play(true);
            assert(lines(.1,2.4)==120&&lines(10,2.4)==120&&lines(-10,2.4)==-120);
            auto glide=[&](double points,bool momentum=false){d.glide(0,points,2.4,momentum);return total(d);};
            assert(glide(39)==0&&glide(1)==120&&glide(39)==0&&glide(-39)==0&&glide(-1)==-120);
            assert(glide(500)==120&&glide(19)==0&&glide(1)==120); // 500 leaves 20 on the way
            assert(glide(39)==0&&glide(200,true)==0&&glide(1)==120);
            glide(39);d.begin();assert(glide(1)==0);
            glide(38);d.play(false);d.play(true);assert(glide(1)==0);
        }
        // A gesture belongs to where it began.
        {
            using Step=GestureStep;
            GestureOwner owner;bool inside=true;int asked=0;
            auto takes=[&](Step step,bool stuck=false){return owner.takes(step,stuck,[&]{++asked;return inside;});};
            assert(takes(Step::Begin));
            inside=false;
            for(Step step:{Step::Move,Step::Move,Step::End,Step::Coast,Step::Coast,Step::Rest})assert(takes(step));
            assert(asked==1&&!takes(Step::Coast)&&!takes(Step::Begin));
            inside=true;
            for(Step step:{Step::Move,Step::End,Step::Coast,Step::Rest})assert(!takes(step));
            assert(asked==2);
            // Without the tap, a beginning over another window is never heard of.
            assert(takes(Step::Begin)&&takes(Step::End)&&!takes(Step::Move)&&!takes(Step::End)&&!takes(Step::Coast));
            assert(asked==3&&takes(Step::Loose)&&asked==4&&!owner.ours);
            inside=false;assert(!takes(Step::Loose)&&asked==5);
            assert(takes(Step::Move,true)&&takes(Step::Loose,true)&&asked==5);
        }
        // From the event to the packets.
        {
            auto rest=[&](int axis=0){
                long sum=0;uint8_t p[24];
                while(read(channel[0],p,24)==24){assert(p[4]==17);sum+=int16_t(p[5+2*axis]<<8|p[6+2*axis]);}
                return sum;
            };
            auto spin=[](double seconds){
                const double until=padNow()+seconds;
                while(padNow()<until)CFRunLoopRunInMode(kCFRunLoopDefaultMode,.005,false);
            };
            const WheelRate rate={2.4,1.2};
            bool inside=true,game=false;
            auto scroll=[&](double y,double x,bool precise,int phase=0,int momentum=0){
                CGEventRef event=CGEventCreateScrollWheelEvent(nullptr,
                    precise?kCGScrollEventUnitPixel:kCGScrollEventUnitLine,2,1,1);
                CGEventSetDoubleValueField(event,precise?kCGScrollWheelEventPointDeltaAxis1:kCGScrollWheelEventFixedPtDeltaAxis1,y);
                CGEventSetDoubleValueField(event,precise?kCGScrollWheelEventPointDeltaAxis2:kCGScrollWheelEventFixedPtDeltaAxis2,x);
                CGEventSetIntegerValueField(event,kCGScrollWheelEventScrollPhase,phase);
                CGEventSetIntegerValueField(event,kCGScrollWheelEventMomentumPhase,momentum);
                NSEvent *e=[NSEvent eventWithCGEvent:event];CFRelease(event);
                assert(bool(e.hasPreciseScrollingDeltas)==precise&&fabs(e.scrollingDeltaY-y)<.01&&fabs(e.scrollingDeltaX-x)<.01);
                assert((e.phase!=NSEventPhaseNone)==(phase!=0)&&(e.momentumPhase!=NSEventPhaseNone)==(momentum!=0));
                wheel(e,rate,game,[&]{return inside;});
            };
            auto now=[&]{wheelSentAt={};};
            now();scroll(.1,0,false);assert(rest()==120);
            now();scroll(-10,0,false);assert(rest()==-960);
            now();scroll(5,0,true);assert(rest()==12);
            now();scroll(0,5,true);assert(rest(1)==-6); // the horizontal wheel turns the other way
            // Two events in less than 2 ms make one more packet, right after.
            now();scroll(5,0,true);scroll(5,0,true);scroll(5,0,true);assert(rest()==12);
            spin(.02);assert(rest()==24);
            now();scroll(4000,0,true);assert(rest()==9600);
            // Began on the image, left it: it goes on, momentum included. Began outside: nothing.
            const int Began=kCGScrollPhaseBegan,Changed=kCGScrollPhaseChanged,Ended=kCGScrollPhaseEnded;
            now();scroll(5,0,true,Began);inside=false;
            now();scroll(5,0,true,Changed);now();scroll(0,0,true,Ended);
            now();scroll(5,0,true,0,kCGMomentumScrollPhaseBegin);now();scroll(5,0,true,0,kCGMomentumScrollPhaseContinue);
            assert(rest()==48);
            now();scroll(5,0,true,Began);inside=true;
            now();scroll(5,0,true,Changed);now();scroll(5,0,true,0,kCGMomentumScrollPhaseContinue);
            assert(rest()==0);
            // Focus loss ends the gesture: its momentum does not come back with the focus.
            now();scroll(5,0,true,Began);assert(rest()==12);
            keyReport(2);check(2,0);
            now();scroll(5,0,true,Changed);now();scroll(5,0,true,0,kCGMomentumScrollPhaseContinue);assert(rest()==0);
            // In a game, whole notches and no momentum.
            game=true;
            now();scroll(30,0,true,Began);now();scroll(30,0,true,Changed);assert(rest()==120);
            now();scroll(100,0,true,0,kCGMomentumScrollPhaseContinue);assert(rest()==0);
            now();scroll(7,0,false);assert(rest()==120);
            game=false;

            // A pinch is the wheel with the right Control down once and up once.
            auto zoom=[&](double magnification,NSEventPhase phase){now();pinch(magnification,phase,game,[&]{return inside;});};
            auto units=[&](int expected){
                uint8_t p[24];assert(read(channel[0],p,24)==24&&p[4]==17&&int16_t(p[5]<<8|p[6])==expected&&!p[7]&&!p[8]);
            };
            const NSEventPhase ends[]={NSEventPhaseEnded,NSEventPhaseCancelled};
            for(NSEventPhase end:ends){
                zoom(0,NSEventPhaseBegan);zoom(.1,NSEventPhaseChanged);check(1,0x9d);units(36);
                zoom(-.05,NSEventPhaseChanged);units(-18);
                zoom(0,end);check(0,0x9d);quiet();
                zoom(0,end);quiet();
            }
            double sum=0;long sent=0;
            zoom(.001,NSEventPhaseBegan);check(1,0x9d);sum+=.001;
            for(int i=0;i<100;i++){zoom(.0037,NSEventPhaseChanged);sum+=.0037;sent+=rest();}
            assert(fabs(sent-sum*360)<1);
            // With no end in sight it lets go in 250 ms, and takes it again if the fingers move on.
            spin(.15);quiet();spin(.15);check(0,0x9d);quiet();
            zoom(.1,NSEventPhaseChanged);check(1,0x9d);units(36);
            // The host lets go of everything here. There is nothing left to release.
            keyReport(2);check(2,0);
            zoom(.1,NSEventPhaseChanged);zoom(0,NSEventPhaseEnded);spin(.3);quiet();
            // What waited in those 2 ms goes before Control is released.
            zoom(.1,NSEventPhaseBegan);pinch(.1,NSEventPhaseChanged,false,[]{return true;});
            pinch(0,NSEventPhaseEnded,false,[]{return true;});
            check(1,0x9d);units(36);units(36);check(0,0x9d);spin(.02);quiet();
            // Pausing or losing the focus with the pinch going on.
            zoom(.1,NSEventPhaseBegan);check(1,0x9d);units(36);
            stopGestures(false);check(0,0x9d);zoom(.1,NSEventPhaseChanged);quiet();
            // The momentum of the scroll before it does not zoom, and a new scroll ends the pinch.
            now();scroll(5,0,true,Began);assert(rest()==12);
            zoom(.1,NSEventPhaseBegan);check(1,0x9d);units(36);
            now();scroll(5,0,true,0,kCGMomentumScrollPhaseContinue);quiet();
            now();scroll(5,0,true,Began);check(0,0x9d);assert(rest()==12);
            // Not in a game, nor over something else.
            game=true;zoom(.1,NSEventPhaseBegan);zoom(.1,NSEventPhaseChanged);zoom(0,NSEventPhaseEnded);game=false;
            inside=false;zoom(.1,NSEventPhaseBegan);inside=true;zoom(.1,NSEventPhaseChanged);quiet();
            // Control already down there, by either key or by Command when it is the Control: no other.
            cmdAsControl=true;
            assert(key(NSEventTypeFlagsChanged,55,NSEventModifierFlagCommand|8));check(1,0x1d);
            zoom(.1,NSEventPhaseBegan);units(36);zoom(0,NSEventPhaseEnded);spin(.3);quiet();
            assert(key(NSEventTypeFlagsChanged,55));check(0,0x1d);
            cmdAsControl=false;
            // A gesture of the Mac before the pinch: Option left the right Control down there, and
            // Command left none.
            cmdAsControl=macShortcuts=true;relativeMode=false;
            assert(key(NSEventTypeFlagsChanged,58,NSEventModifierFlagOption|0x20));check(1,0x38);
            assert(key(NSEventTypeKeyDown,123,NSEventModifierFlagOption|0x20));check(1,0x9d);check(0,0x38);check(1,0xcb);
            zoom(.1,NSEventPhaseBegan);units(36);zoom(0,NSEventPhaseEnded);quiet();
            assert(key(NSEventTypeKeyUp,123,NSEventModifierFlagOption|0x20));check(0,0xcb);
            assert(key(NSEventTypeFlagsChanged,58));check(0,0x9d);
            assert(key(NSEventTypeFlagsChanged,55,NSEventModifierFlagCommand|8));check(1,0x1d);
            assert(key(NSEventTypeKeyDown,123,NSEventModifierFlagCommand|8));
            check(1,0x76);check(0,0x76);check(0,0x1d);check(1,0xc7);
            zoom(.1,NSEventPhaseBegan);check(1,0x9d);units(36);zoom(0,NSEventPhaseEnded);check(0,0x9d);quiet();
            assert(key(NSEventTypeKeyUp,123,NSEventModifierFlagCommand|8));check(0,0xc7);
            assert(key(NSEventTypeFlagsChanged,55));quiet();
            // The scroll after one does not zoom, nor what is left of it.
            assert(key(NSEventTypeFlagsChanged,58,NSEventModifierFlagOption|0x20));check(1,0x38);
            assert(key(NSEventTypeKeyDown,123,NSEventModifierFlagOption|0x20));check(1,0x9d);check(0,0x38);check(1,0xcb);
            assert(key(NSEventTypeKeyUp,123,NSEventModifierFlagOption|0x20));check(0,0xcb);
            inside=false;now();scroll(5,0,true,Began);quiet(); // over something else it is not for the other computer
            inside=true;now();scroll(5,0,true,Began);check(0,0x9d);assert(rest()==12);
            now();scroll(5,0,true,0,kCGMomentumScrollPhaseContinue);assert(rest()==12);
            assert(key(NSEventTypeFlagsChanged,58));quiet();
            cmdAsControl=macShortcuts=false;
            // The same key put down in the middle stays down when the pinch ends.
            zoom(.1,NSEventPhaseBegan);check(1,0x9d);units(36);
            assert(key(NSEventTypeFlagsChanged,62,NSEventModifierFlagControl|0x2000));check(1,0x9d);
            zoom(0,NSEventPhaseEnded);quiet();
            assert(key(NSEventTypeFlagsChanged,62));check(0,0x9d);
            assert(swipeButton(1)==8&&swipeButton(-1)==16&&!swipeButton(0)&&!swipeButton(.5)&&!swipeButton(-.5));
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
