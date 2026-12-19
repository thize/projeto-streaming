#pragma once
// Opt-in, per-output visual cover. Never captures or hooks any input.
static LRESULT CALLBACK coverProc(HWND hwnd,UINT msg,WPARAM w,LPARAM l){
    if(msg==WM_CLOSE||msg==WM_HOTKEY||msg==WM_DISPLAYCHANGE||msg==WM_LBUTTONUP){
        PostQuitMessage(0);
        return 0;
    }
    if(msg==WM_PAINT){
        PAINTSTRUCT p{};
        auto dc=BeginPaint(hwnd,&p);
        RECT r;GetClientRect(hwnd,&r);
        FillRect(dc,&r,(HBRUSH)GetStockObject(BLACK_BRUSH));
        SetBkMode(dc,TRANSPARENT);SetTextColor(dc,RGB(180,200,210));
        DrawTextW(dc,L"Stream  |  Clique para sair  |  Ctrl + Alt + Shift + F10",-1,&r,DT_CENTER|DT_VCENTER|DT_SINGLELINE);
        EndPaint(hwnd,&p);return 0;
    }
    return DefWindowProcW(hwnd,msg,w,l);
}
static int cover(const char* target){
    auto pipe=GetStdHandle(STD_INPUT_HANDLE);
    if(!pipe||GetFileType(pipe)!=FILE_TYPE_PIPE)return 10;
    bool preview=!strcmp(target,"--preview");
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    DEVMODEA d{};d.dmSize=sizeof d;
    int x=30,y=30,w=520,h=100;
    if(!preview){
        if(!EnumDisplaySettingsExA(target,ENUM_CURRENT_SETTINGS,&d,0))return 11;
        x=d.dmPosition.x;y=d.dmPosition.y;w=d.dmPelsWidth;h=d.dmPelsHeight;
        if(!w||!h)return 11;
    }
    WNDCLASSW cls{};cls.lpfnWndProc=coverProc;cls.hInstance=GetModuleHandleW(nullptr);
    cls.lpszClassName=L"StreamPrivacyCover";cls.hCursor=LoadCursorW(nullptr,MAKEINTRESOURCEW(32512));
    if(!RegisterClassW(&cls))return 12;
    HWND hwnd=CreateWindowExW(WS_EX_TOPMOST|WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW,cls.lpszClassName,
        L"Stream",WS_POPUP,x,y,w,h,nullptr,nullptr,cls.hInstance,nullptr);
    if(!hwnd)return 13;
    if(!preview&&!RegisterHotKey(hwnd,1,MOD_CONTROL|MOD_ALT|MOD_SHIFT|MOD_NOREPEAT,VK_F10))return 14;
    ShowWindow(hwnd,SW_SHOWNOACTIVATE);UpdateWindow(hwnd);
    RECT r{};
    if(!GetWindowRect(hwnd,&r)||r.left!=x||r.top!=y||r.right-r.left!=w||r.bottom-r.top!=h)return 15;
    puts("READY");fflush(stdout);
    bool running=true;
    while(running){
        DWORD available=0;
        if(!PeekNamedPipe(pipe,nullptr,0,nullptr,&available,nullptr)||available)break;
        MsgWaitForMultipleObjects(0,nullptr,FALSE,100,QS_ALLINPUT);
        MSG m{};
        while(PeekMessageW(&m,nullptr,0,0,PM_REMOVE)){
            if(m.message==WM_QUIT){running=false;break;}
            DispatchMessageW(&m);
        }
    }
    if(!preview)UnregisterHotKey(hwnd,1);
    DestroyWindow(hwnd);
    return 0;
}
