#pragma once
#include <cmath>
#include <string>
struct Contacts {
    UINT32 ids[2]{};
    unsigned short x[2]{},y[2]{},pressure[2]{};
    unsigned mask=0,repeat=0,sequence=0;
    void clear(){if(mask)repeat=3;mask=0;ids[0]=ids[1]=0;}
    void point(unsigned i,UINT32 id,unsigned short px,unsigned short py,unsigned short force){
        if(id){mask|=1u<<i;x[i]=px;y[i]=py;pressure[i]=force;}
        else if(ids[i]){mask&=~(1u<<i);repeat=3;}
        ids[i]=id;
    }
    void touch(HWND h,WPARAM w,UINT msg){
        UINT32 id=GET_POINTERID_WPARAM(w);
        POINTER_TOUCH_INFO info{};
        if(!GetPointerTouchInfo(id,&info))return;
        int slot=ids[0]==id?0:ids[1]==id?1:-1;
        if(slot<0&&msg==WM_POINTERDOWN)slot=!ids[0]?0:!ids[1]?1:-1;
        if(slot<0)return;
        if(msg==WM_POINTERUP||!(info.pointerInfo.pointerFlags&POINTER_FLAG_INCONTACT)||
            (info.pointerInfo.pointerFlags&POINTER_FLAG_CANCELED)){
            point(slot,0,0,0,0);return;
        }
        RECT r{};GetClientRect(h,&r);
        POINT p=info.pointerInfo.ptPixelLocation;
        if(!ScreenToClient(h,&p)||!PtInRect(&r,p)){point(slot,0,0,0,0);return;}
        point(slot,id,(unsigned short)(65535LL*p.x/std::max(1L,r.right-1)),
            (unsigned short)(65535LL*p.y/std::max(1L,r.bottom-1)),
            (unsigned short)std::min(1024u,info.pressure));
    }
    void send(bool focus,bool muted){
        if(!focus)clear();
        if(!mask&&!repeat)return;
        if(repeat)--repeat;
        unsigned char data[24]{};
        auto word=[&](int offset,unsigned v){data[offset]=(unsigned char)(v>>8);data[offset+1]=(unsigned char)v;};
        ++sequence;word(0,sequence>>16);word(2,sequence);
        data[4]=15;data[5]=(unsigned char)mask;data[14]=focus;data[17]=muted;
        for(int i=0;i<2;i++){word(6+i*4,x[i]);word(8+i*4,y[i]);word(18+i*2,pressure[i]);}
        if(_write(1,data,sizeof(data))!=sizeof(data))throw std::runtime_error("touch pipe");
    }
};
// Optional SDL3 runtime, explicitly enabled and loaded only from the app directory.
// No work or secondary input library for normal XInput-only sessions.
struct Sensors {
    HMODULE lib=nullptr;
    void* pad=nullptr;
    bool gyro=false,touch=false,live=false;
    double dx=0,dy=0;
    ULONGLONG previous=0,retry=0;
    bool (*init)(unsigned)=nullptr;
    void (*quit)(unsigned)=nullptr;
    unsigned* (*list)(int*)=nullptr;
    void (*release)(void*)=nullptr;
    void* (*open)(unsigned)=nullptr;
    void (*close)(void*)=nullptr;
    bool (*connected)(void*)=nullptr;
    void (*update)()=nullptr;
    void (*events)(bool)=nullptr;
    bool (*enable)(void*,int,bool)=nullptr;
    bool (*sample)(void*,int,float*,int)=nullptr;
    bool (*finger)(void*,int,int,bool*,float*,float*,float*)=nullptr;
    void start(bool motion,bool fingers){
        if(!motion&&!fingers)return;
        wchar_t path[32768]{};
        DWORD n=GetModuleFileNameW(nullptr,path,32768);
        if(!n||n>=32768)return;
        auto file=std::wstring(path,n);
        file.resize(file.rfind(L'\\')+1);
        file+=L"native\\SDL3.dll";
        lib=LoadLibraryExW(file.c_str(),nullptr,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(!lib){fprintf(stderr,"SDL3 unavailable; motion disabled\n");return;}
#define SDL_PROC(field,name) field=reinterpret_cast<decltype(field)>(GetProcAddress(lib,"SDL_" #name));if(!field){stop();return;}
        SDL_PROC(init,InitSubSystem)
        SDL_PROC(quit,QuitSubSystem)
        SDL_PROC(list,GetGamepads)
        SDL_PROC(release,free)
        SDL_PROC(open,OpenGamepad)
        SDL_PROC(close,CloseGamepad)
        SDL_PROC(connected,GamepadConnected)
        SDL_PROC(update,UpdateGamepads)
        SDL_PROC(events,SetGamepadEventsEnabled)
        SDL_PROC(enable,SetGamepadSensorEnabled)
        SDL_PROC(sample,GetGamepadSensorData)
        SDL_PROC(finger,GetGamepadTouchpadFinger)
#undef SDL_PROC
        if(!init(0x2000)){stop();return;}
        live=true;events(false);gyro=motion;touch=fingers;
    }
    void reset(){
        if(pad){close(pad);pad=nullptr;}
        previous=0;dx=dy=0;
    }
    void stop(){
        reset();if(live)quit(0x2000);live=false;
        if(lib)FreeLibrary(lib);lib=nullptr;
    }
    void poll(bool focus,unsigned& x,unsigned& y,Contacts& out){
        if(!live)return;
        if(!focus){reset();return;}
        auto now=GetTickCount64();
        if(!pad&&now<retry)return;
        update();
        if(pad&&!connected(pad)){reset();if(touch)out.clear();}
        if(!pad){
            int count=0;
            auto ids=list(&count);
            if(ids&&count>0)pad=open(ids[0]);
            if(ids)release(ids);
            retry=now+1000;
            if(!pad)return;
            if(gyro)enable(pad,2,true);
        }
        float r[3]{};
        if(gyro&&sample(pad,2,r,3)&&previous){
            double dt=std::min(40ULL,now-previous)*.001;
            auto delta=[&](float f){return std::isfinite(f)&&std::abs(f)>.025?dt*420*std::clamp(f,-10.f,10.f):0.;};
            dx-=delta(r[1]);dy-=delta(r[0]);
            x+=int(dx);y+=int(dy);dx-=int(dx);dy-=int(dy);
        }
        previous=now;
        if(touch)for(int i=0;i<2;++i){
            bool down=false;float u=0,v=0,p=0;
            if(finger(pad,0,i,&down,&u,&v,&p)&&down&&std::isfinite(u)&&std::isfinite(v)&&std::isfinite(p))
                out.point(i,i+1,(unsigned short)(std::clamp(u,0.f,1.f)*65535),
                    (unsigned short)(std::clamp(v,0.f,1.f)*65535),(unsigned short)(std::clamp(p,0.f,1.f)*1024));
            else out.point(i,0,0,0,0);
        }
    }
};
