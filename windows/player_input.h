#pragma once
// Only events addressed to our own foreground player. No background hooks.
// Escape always belongs to the local client.
#include "extra_input.h"
struct PlayerInput {
    Contacts contacts;
    Sensors sensors;
    static bool flag(const char* k){const char* value=getenv(k);return value&&!strcmp(value,"1");}
    bool touch=flag("STREAM_TOUCH");
    bool microphone=getenv("STREAM_MIC_GRANTED")!=nullptr;
    bool muted=false,focused=false,positioned=false;
    const char* mode=getenv("STREAM_MOUSE");
    bool absolute=mode&&!strcmp(mode,"absolute");
    bool enabled=absolute||(mode&&!strcmp(mode,"relative"));
    unsigned seq=0,x=0,y=0;
    unsigned char pen[6]{};
    bool ink=getenv("STREAM_PEN")&&atoi(getenv("STREAM_PEN"))==1;
    unsigned char keys=0,buttons=0;
    Clock::time_point last{};
    void title(HWND h){
        if(microphone)SetWindowTextW(h,muted?L"Stream  |  Mic desligado  |  F8":L"Stream  |  MIC ATIVO  |  F8 silenciar");
    }
    void init(HWND h){
        if(!enabled&&!microphone)return;
        _setmode(_fileno(stdout),_O_BINARY);
        title(h);
        if(enabled)sensors.start(!absolute&&flag("STREAM_GYRO"),touch&&flag("STREAM_TOUCHPAD"));
        if(enabled&&!absolute){
            RAWINPUTDEVICE d{1,2,0,h};
            if(!RegisterRawInputDevices(&d,1,sizeof(d)))throw std::runtime_error("mouse");
        }
    }
    void event(HWND h,UINT msg,WPARAM w,LPARAM l){
        if(!enabled&&!microphone)return;
        if(msg==WM_DESTROY){sensors.stop();contacts.clear();return;}
        if(msg==WM_POINTERCAPTURECHANGED)contacts.clear();
        if(msg==WM_KILLFOCUS){contacts.clear();focused=false;pen[0]=0;positioned=false;keys=buttons=0;last={};return;}
        if(GetForegroundWindow()!=h)return;
        focused=true;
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
                RECT r{};GetClientRect(h,&r);
                POINT pt=info.pointerInfo.ptPixelLocation;
                if(!ScreenToClient(h,&pt))return;
                positioned=true;
                x=unsigned(std::clamp(pt.x*65535LL/std::max(1L,r.right-1),0LL,65535LL));
                y=unsigned(std::clamp(pt.y*65535LL/std::max(1L,r.bottom-1),0LL,65535LL));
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
        if(msg==WM_LBUTTONDOWN||msg==WM_RBUTTONDOWN){buttons|=msg==WM_LBUTTONDOWN?1:2;SetCapture(h);}
        if(msg==WM_LBUTTONUP||msg==WM_RBUTTONUP){buttons&=msg==WM_LBUTTONUP?~1u:~2u;if(!buttons)ReleaseCapture();}
        if(msg==WM_CAPTURECHANGED)buttons=0;
        if(msg==WM_MOUSEMOVE&&absolute){
            positioned=true;
            RECT r{};GetClientRect(h,&r);
            auto norm=[](int p,int size){return unsigned(std::clamp(p*65535LL/std::max(1,size-1),0LL,65535LL));};
            x=norm(short(LOWORD(l)),r.right);y=norm(short(HIWORD(l)),r.bottom);
        }
        if(msg==WM_INPUT&&!absolute&&GET_RAWINPUT_CODE_WPARAM(w)==RIM_INPUT){
            RAWINPUT raw{};UINT size=sizeof(raw);
            if(GetRawInputData((HRAWINPUT)l,RID_INPUT,&raw,&size,sizeof(RAWINPUTHEADER))==sizeof(raw)
                &&raw.header.dwType==RIM_TYPEMOUSE&&!(raw.data.mouse.usFlags&MOUSE_MOVE_ABSOLUTE)){
                x+=unsigned(raw.data.mouse.lLastX);y+=unsigned(raw.data.mouse.lLastY);
            }
        }
    }
    void send(HWND h){
        if(!h||(!enabled&&!microphone))return;
        auto now=Clock::now();
        if(now-last<std::chrono::milliseconds(enabled?7:100))return;
        last=now;
        bool active=enabled&&focused&&GetForegroundWindow()==h;
        sensors.poll(active,x,y,contacts);
        if(touch)contacts.send(active,muted);
        unsigned char packet[24]{};
        memcpy(packet+18,pen,6);
        auto store=[](unsigned char* p,unsigned v){for(int i=0;i<4;++i)p[i]=(unsigned char)(v>>(24-8*i));};
        store(packet,++seq);packet[4]=10;packet[5]=keys;store(packet+6,x);store(packet+10,y);
        packet[14]=enabled&&focused&&(!absolute||positioned)&&GetForegroundWindow()==h;
        packet[15]=buttons;packet[16]=absolute;packet[17]=muted;
        if(_write(1,packet,sizeof(packet))!=sizeof(packet))throw std::runtime_error("local input channel");
    }
};
static PlayerInput controls;


