#pragma once
// Only events addressed to our own foreground player. No background hooks.
// Escape always belongs to the local client.
#include "extra_input.h"
static void (*onFullscreenToggle)(HWND)=nullptr;
struct PlayerInput {
    Contacts contacts;
    Sensors sensors;
    static bool flag(const char* k){const char* value=getenv(k);return value&&!strcmp(value,"1");}
    bool desktop=flag("STREAM_DESKTOP_INPUT"),ready=false,grabbed=false;
    bool touch=flag("STREAM_TOUCH")&&!desktop;
    bool microphone=getenv("STREAM_MIC_GRANTED")!=nullptr;
    bool muted=false,focused=false,positioned=false;
    const char* mode=getenv("STREAM_MOUSE");
    bool absolute=mode&&!strcmp(mode,"absolute");
    bool enabled=absolute||(mode&&!strcmp(mode,"relative"));
    unsigned seq=0,x=0,y=0;
    unsigned char pen[6]{};
    bool ink=getenv("STREAM_PEN")&&atoi(getenv("STREAM_PEN"))==1;
    unsigned char keys=0,buttons=0;
    RECT videoArea{0,0,0,0};
    Clock::time_point last{};
    void setVideoArea(RECT r){videoArea=r;}
    void key(unsigned char kind,unsigned char code=0){
        unsigned char packet[24]{};
        packet[4]=16;packet[5]=kind;packet[6]=code;
        if(_write(1,packet,24)!=24)PostQuitMessage(1);
    }
    void grab(HWND h,bool on){
        if(on==grabbed)return;
        RAWINPUTDEVICE dev{1,2,on?0u:DWORD(RIDEV_REMOVE),on?h:nullptr};
        if(!RegisterRawInputDevices(&dev,1,sizeof(dev))&&on)return;
        if(on){
            RECT r{};GetClientRect(h,&r);
            MapWindowPoints(h,nullptr,reinterpret_cast<POINT*>(&r),2);
            ClipCursor(&r);ShowCursor(FALSE);
        }else{ClipCursor(nullptr);ShowCursor(TRUE);}
        grabbed=on;absolute=!on;positioned=false;x=y=0;
    }
    void title(HWND h){
        if(desktop){
            SetWindowTextW(h,L"Stream  |  Ctrl+Alt+Shift+X: tela cheia  |  Ctrl+Alt+Shift+M: mouse  |  Ctrl+Alt+Shift+Q: sair");
            return;
        }
        if(microphone)SetWindowTextW(h,muted?L"Stream  |  Mic desligado  |  F8":L"Stream  |  MIC ATIVO  |  F8 silenciar");
    }
    void init(HWND h){
        if(!enabled&&!microphone)return;
        _setmode(_fileno(stdout),_O_BINARY);
        ready=true;focused=GetForegroundWindow()==h;title(h);
        if(enabled)sensors.start(!absolute&&flag("STREAM_GYRO"),touch&&flag("STREAM_TOUCHPAD"));
        if(enabled&&!absolute){
            RAWINPUTDEVICE d{1,2,0,h};
            if(!RegisterRawInputDevices(&d,1,sizeof(d)))throw std::runtime_error("mouse");
        }
    }
    void event(HWND h,UINT msg,WPARAM w,LPARAM l){
        if(!enabled&&!microphone)return;
        if(desktop&&!ready)return;
        if(desktop&&(msg==WM_KILLFOCUS||msg==WM_DESTROY)){
            key(2);grab(h,false);buttons=0;focused=false;
        }
        if(msg==WM_DESTROY){sensors.stop();contacts.clear();return;}
        if(msg==WM_POINTERCAPTURECHANGED)contacts.clear();
        if(msg==WM_KILLFOCUS){contacts.clear();focused=false;pen[0]=0;positioned=false;keys=buttons=0;last={};return;}
        if(GetForegroundWindow()!=h)return;
        focused=true;
        if(desktop&&(msg==WM_KEYDOWN||msg==WM_KEYUP||msg==WM_SYSKEYDOWN||msg==WM_SYSKEYUP)){
            bool down=msg==WM_KEYDOWN||msg==WM_SYSKEYDOWN;
            auto held=[](int vk){return (GetKeyState(vk)&0x8000)!=0;};
            bool local=held(VK_CONTROL)&&held(VK_SHIFT)&&held(VK_MENU);
            if(down&&local&&w>='1'&&w<='6'){
                static constexpr unsigned char chords[][3]={
                    {0xdb},{0x38,0x0f},{0xdb,0x0f},{0xdb,0x20},{0xdb,0x13},{0x1d,0x2a,0x01}
                };
                if(l&(1L<<30))return;
                key(2);
                for(auto code:chords[w-'1'])if(code)key(1,code);
                for(int i=2;i>=0;i--)if(auto code=chords[w-'1'][i])key(0,code);
                return;
            }
            if(down&&local&&(w=='Q'||w=='M'||w=='D'||w=='O'||w=='X'||w=='F'||w==VK_F8)){
                if(l&(1L<<30))return;
                key(2);
                if(w=='Q')PostQuitMessage(0);
                if(w=='M')grab(h,!grabbed);
                if(w=='D')ShowWindow(h,SW_MINIMIZE);
                if(w=='O')metrics.toggle(h);
                if((w=='X'||w=='F')&&onFullscreenToggle)onFullscreenToggle(h);
                if(w==VK_F8&&microphone)muted=!muted;
                return;
            }
            unsigned scan=((l>>16)&127)|((l>>17)&128);
            if(scan)key(down,static_cast<unsigned char>(scan));
            return;
        }
        if(desktop&&(msg==WM_MOUSEWHEEL||msg==WM_MOUSEHWHEEL)){
            unsigned char p[24]{};p[4]=17;
            int offset=msg==WM_MOUSEWHEEL?5:7;
            unsigned short delta=HIWORD(w);p[offset]=delta>>8;p[offset+1]=delta;
            if(_write(1,p,24)!=24)PostQuitMessage(1);
            return;
        }
        if(msg==WM_KEYDOWN&&w==VK_F8&&!(l&(1L<<30))&&microphone){
            muted=!muted;title(h);last={};return;
        }
        if(!enabled)return;
        if(touch&&!sensors.touch&&(msg==WM_POINTERDOWN||msg==WM_POINTERUPDATE||msg==WM_POINTERUP)){
            contacts.touch(h,w,msg);last={};
        }
        // Do not turn the primary touch into an extra left click.
        if(touch&&msg>=WM_MOUSEFIRST&&msg<=WM_MOUSELAST&&
            (GetMessageExtraInfo()&0xffffff80)==0xff515780)return;
        if(absolute&&ink&&(msg==WM_POINTERDOWN||msg==WM_POINTERUPDATE||msg==WM_POINTERUP)){
            POINTER_PEN_INFO info{};
            if(GetPointerPenInfo(GET_POINTERID_WPARAM(w),&info)){
                RECT client{};GetClientRect(h,&client);
                RECT r=(videoArea.right>videoArea.left&&videoArea.bottom>videoArea.top)?videoArea:client;
                POINT pt=info.pointerInfo.ptPixelLocation;
                if(!ScreenToClient(h,&pt))return;
                positioned=true;
                long rw=std::max(1L,r.right-r.left-1);
                long rh=std::max(1L,r.bottom-r.top-1);
                x=unsigned(std::clamp((pt.x-r.left)*65535LL/rw,0LL,65535LL));
                y=unsigned(std::clamp((pt.y-r.top)*65535LL/rh,0LL,65535LL));
                pen[0]=msg!=WM_POINTERUP&&(info.pointerInfo.pointerFlags&POINTER_FLAG_INCONTACT);
                pen[1]=info.pressure>>8;pen[2]=info.pressure;pen[3]=info.tiltX;pen[4]=info.tiltY;
                last={};
            }
        }
        if(msg==WM_KEYDOWN||msg==WM_KEYUP){
            const unsigned char controls[]={'W','A','S','D',VK_SPACE,'E','F'};
            for(unsigned i=0;i<7;i++)if(w==controls[i]){
                if(msg==WM_KEYDOWN)keys|=1u<<i;else keys&=~(1u<<i);
            }
        }
        bool click=msg==WM_LBUTTONDOWN||msg==WM_LBUTTONUP||msg==WM_RBUTTONDOWN||msg==WM_RBUTTONUP;
        if(desktop&&(msg==WM_MBUTTONDOWN||msg==WM_MBUTTONUP||msg==WM_XBUTTONDOWN||msg==WM_XBUTTONUP)){
            click=true;
            unsigned bit=(msg==WM_MBUTTONDOWN||msg==WM_MBUTTONUP)?4:(HIWORD(w)==XBUTTON1?8:16);
            if(msg==WM_MBUTTONDOWN||msg==WM_XBUTTONDOWN){buttons|=bit;SetCapture(h);}
            else{buttons&=~bit;if(!buttons)ReleaseCapture();}
        }
        if(msg==WM_LBUTTONDOWN||msg==WM_RBUTTONDOWN){buttons|=msg==WM_LBUTTONDOWN?1:2;SetCapture(h);}
        if(msg==WM_LBUTTONUP||msg==WM_RBUTTONUP){buttons&=msg==WM_LBUTTONUP?~1u:~2u;if(!buttons)ReleaseCapture();}
        if(msg==WM_CAPTURECHANGED)buttons=0;
        if((msg==WM_MOUSEMOVE||click)&&absolute){
            positioned=true;
            RECT client{};GetClientRect(h,&client);
            RECT r=(videoArea.right>videoArea.left&&videoArea.bottom>videoArea.top)?videoArea:client;
            auto norm=[](long p,long lo,long hi){return unsigned(std::clamp((p-lo)*65535LL/std::max(1L,hi-lo-1),0LL,65535LL));};
            x=norm(short(LOWORD(l)),r.left,r.right);y=norm(short(HIWORD(l)),r.top,r.bottom);
        }
        if(desktop&&click){last={};send(h);}
        if(msg==WM_MOUSEMOVE&&absolute){send(h);}
        if(msg==WM_INPUT&&!absolute&&GET_RAWINPUT_CODE_WPARAM(w)==RIM_INPUT){
            RAWINPUT raw{};UINT size=sizeof(raw);
            if(GetRawInputData((HRAWINPUT)l,RID_INPUT,&raw,&size,sizeof(RAWINPUTHEADER))==sizeof(raw)
                &&raw.header.dwType==RIM_TYPEMOUSE&&!(raw.data.mouse.usFlags&MOUSE_MOVE_ABSOLUTE)){
                x+=unsigned(raw.data.mouse.lLastX);y+=unsigned(raw.data.mouse.lLastY);
                send(h);
            }
        }
    }
    void send(HWND h){
        if(!h||(!enabled&&!microphone))return;
        auto now=Clock::now();
        if(now-last<std::chrono::milliseconds(enabled?2:100))return;
        last=now;
        bool active=enabled&&focused&&GetForegroundWindow()==h;
        if(desktop)key(active?3:2);
        sensors.poll(active,x,y,contacts);
        if(touch)contacts.send(active,muted);
        unsigned char packet[24]{};
        memcpy(packet+18,pen,6);
        auto store=[](unsigned char* p,unsigned v){for(int i=0;i<4;++i)p[i]=(unsigned char)(v>>(24-8*i));};
        store(packet,++seq);packet[4]=10;packet[5]=keys;store(packet+6,x);store(packet+10,y);
        packet[14]=enabled&&focused&&(!absolute||positioned)&&GetForegroundWindow()==h;
        packet[15]=buttons&3;if(desktop)packet[18]=buttons&28;packet[16]=absolute;packet[17]=muted;
        if(_write(1,packet,sizeof(packet))!=sizeof(packet))throw std::runtime_error("local input channel");
    }
};
static PlayerInput controls;


