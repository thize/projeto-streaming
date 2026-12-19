#include <d3d11_1.h>
#include <wrl/client.h>
#include <dwmapi.h>
#include "engine_nvenc.h"
using Microsoft::WRL::ComPtr;
static void dx(HRESULT hr){if(FAILED(hr))throw std::runtime_error("D3D11");}
static long long tick(){LARGE_INTEGER v;QueryPerformanceCounter(&v);return v.QuadPart;}
static bool blue=false;
static LRESULT CALLBACK proc(HWND h,UINT msg,WPARAM w,LPARAM l){
    if(msg==WM_APP+7){blue=w!=0;return 0;}
    if(msg==WM_CLOSE){PostQuitMessage(0);return 0;}
    return DefWindowProcW(h,msg,w,l);
}
int main()try{
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    WNDCLASSW wc{};wc.hInstance=GetModuleHandleW(nullptr);wc.lpfnWndProc=proc;wc.lpszClassName=L"FrameTest";
    RegisterClassW(&wc);
    auto win=CreateWindowW(wc.lpszClassName,L"FrameTest",WS_POPUP,40,60,1920,1080,nullptr,nullptr,wc.hInstance,nullptr);
    if(!win)return 1;
    DXGI_SWAP_CHAIN_DESC s{};s.BufferDesc.Width=1920;s.BufferDesc.Height=1080;s.BufferDesc.Format=DXGI_FORMAT_B8G8R8A8_UNORM;
    s.SampleDesc.Count=1;s.BufferUsage=DXGI_USAGE_RENDER_TARGET_OUTPUT;s.BufferCount=2;s.OutputWindow=win;s.Windowed=TRUE;
    s.SwapEffect=DXGI_SWAP_EFFECT_FLIP_DISCARD;
    ComPtr<ID3D11Device> dev;ComPtr<ID3D11DeviceContext> base;ComPtr<ID3D11DeviceContext1> ctx;ComPtr<IDXGISwapChain> swap;
    dx(D3D11CreateDeviceAndSwapChain(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,D3D11_CREATE_DEVICE_BGRA_SUPPORT,nullptr,0,
        D3D11_SDK_VERSION,&s,&swap,&dev,nullptr,&base));dx(base.As(&ctx));
    ComPtr<ID3D11Texture2D> back;dx(swap->GetBuffer(0,IID_PPV_ARGS(&back)));
    D3D11_TEXTURE2D_DESC desc{};
    back->GetDesc(&desc);
    desc.BindFlags=D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE;
    desc.MiscFlags=0;
    ComPtr<ID3D11Texture2D> target;
    dx(dev->CreateTexture2D(&desc,nullptr,&target));
    ComPtr<ID3D11RenderTargetView> view;dx(dev->CreateRenderTargetView(target.Get(),nullptr,&view));
    EngineEncoder encoder;
    bool direct=!channel().empty();
    if(direct)encoder.open(dev.Get(),target.Get(),60,6000);
    ShowWindow(win,SW_SHOWNOACTIVATE);
    printf("%llu\n",(unsigned long long)win);fflush(stdout);
    LARGE_INTEGER freq;QueryPerformanceFrequency(&freq);
    HANDLE timer=CreateWaitableTimerExW(nullptr,nullptr,2,TIMER_ALL_ACCESS);
    if(!timer)return 4;
    double step=freq.QuadPart/60.,next=tick();
    int lead=getenv("SCENE_LEAD")?atoi(getenv("SCENE_LEAD")):0;
    DWM_TIMING_INFO timing{};timing.cbSize=sizeof timing;
    if(lead&&SUCCEEDED(DwmGetCompositionTimingInfo(nullptr,&timing))&&timing.qpcVBlank){
        next=timing.qpcVBlank-lead*freq.QuadPart/1000.;
        while(next<tick())next+=step;
    }
    const float palette[][4]={{1,1,1,1},{1,1,0,1},{0,1,1,1},{0,1,0,1},{1,0,1,1},{1,0,0,1},{0,0,1,1},{.05f,.1f,.2f,1}};
#ifdef STREAM_TEST_MOTION
    static unsigned pixels[256][512];
    unsigned seed=7823;
    D3D11_BOX area={704,740,0,1216,996,1};
#endif
    unsigned skipped=0;
    for(int i=0;i<3600;i++){
        double dt=next-tick();
        if(dt>0){LARGE_INTEGER delay;delay.QuadPart=-(long long)(dt*1e7/freq.QuadPart)-1;
          SetWaitableTimer(timer,&delay,0,nullptr,nullptr,FALSE);WaitForSingleObject(timer,100);}
        next+=step;
        while(next<tick()){next+=step;skipped++;}
        MSG msg{};while(PeekMessageW(&msg,nullptr,0,0,PM_REMOVE)){if(msg.message==WM_QUIT)return 0;DispatchMessageW(&msg);}
        if(direct&&!encoder.connected())encoder.connect();
        static bool last=false;
        if(last!=blue){fprintf(stderr,"RENDER %.8f\n",double(tick())/freq.QuadPart);last=blue;}
        ctx->ClearRenderTargetView(view.Get(),palette[7]);
        auto rect=[&](int x,int y,int w,int h,int c){D3D11_RECT r{x,y,x+w,y+h};ctx->ClearView(view.Get(),palette[c],&r,1);};
        for(int k=0;k<7;k++)rect(k*275,0,275,710,k);
        rect(180,240,260,270,blue?6:5);
        rect((i*9)%1790,800,120,120,0);
#ifdef STREAM_TEST_MOTION
        // Deterministic texture changes below the seven color samples.
        for(int y=0;y<256;y+=2)for(int x=0;x<512;x+=2){
            seed=1664525u*seed+1013904223u;
            unsigned color=0xff000000u|((seed>>24)*0x010101u);
            pixels[y][x]=pixels[y+1][x]=pixels[y][x+1]=pixels[y+1][x+1]=color;
        }
        ctx->UpdateSubresource(target.Get(),0,&area,pixels,sizeof(pixels[0]),0);
#endif
        auto begin=tick();
        if(encoder.connected()){encoder.submit();}
        auto end=tick();
        ctx->CopyResource(back.Get(),target.Get());
        dx(swap->Present(0,0));
        fprintf(stderr,"FRAME %.8f %.5f %u\n",double(begin)/freq.QuadPart,1000.*(end-begin)/freq.QuadPart,skipped);
    }
    CloseHandle(timer);return 0;
}catch(const std::exception& e){fprintf(stderr,"%s\n",e.what());return 2;}


