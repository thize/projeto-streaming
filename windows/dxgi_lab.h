#pragma once
#include "dxgi_strip.h"
#include <string>

namespace m2 {
struct Lab {
    bool requested=false;
    unsigned saved=0;
    std::wstring directory;

    void start(bool raw) {
        auto flag=getenv("M2_DXGI_BARS");
        auto path=_wgetenv(L"STREAM_REPORT_DIR");
        if (!raw || !flag || strcmp(flag,"1") || !path || !*path) return;
        std::wstring fresh=std::wstring(path)+L"\\dxgi";
        if (!CreateDirectoryW(fresh.c_str(),nullptr)) throw std::runtime_error("lab directory");
        directory=fresh;
    }
    bool key(HWND hwnd, UINT msg, WPARAM key, LPARAM flags) {
        if (directory.empty() || key!=VK_F8 || (msg!=WM_KEYDOWN && msg!=WM_KEYUP)) return false;
        if (msg==WM_KEYDOWN && !(flags&(1L<<30)) && saved<70 && hwnd==GetForegroundWindow())
            requested=true;
        return true;
    }
    void sample(HWND hwnd, AVD3D11VADeviceContext* gpu, IDXGISwapChain2* swap,
                unsigned width, unsigned height, int64_t frame) {
        if (!requested) return;
        requested=false;
        if (hwnd!=GetForegroundWindow() || frame<=0 || width>16384 || height/8+rows>height) return;
        ComPtr<ID3D11Texture2D> src, dst;
        DX(swap->GetBuffer(0,IID_PPV_ARGS(&src)));
        D3D11_TEXTURE2D_DESC td{};
        src->GetDesc(&td);
        if (td.Format!=DXGI_FORMAT_B8G8R8A8_UNORM || width!=td.Width || height!=td.Height) return;
        td.Height=rows;
        td.Usage=D3D11_USAGE_STAGING;
        td.BindFlags=td.MiscFlags=0;
        td.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
        DX(gpu->device->CreateTexture2D(&td,nullptr,&dst));
        D3D11_BOX box{0,height/8,0,width,height/8+rows,1};
        auto ctx=gpu->device_context;
        ctx->CopySubresourceRegion(dst.Get(),0,0,0,0,src.Get(),0,&box);
        D3D11_MAPPED_SUBRESOURCE mapped{};
        DX(ctx->Map(dst.Get(),0,D3D11_MAP_READ,0,&mapped));
        auto bytes=rgb(static_cast<const unsigned char*>(mapped.pData),mapped.RowPitch,width);
        ctx->Unmap(dst.Get(),0);
        if (bytes.empty()) {
            fprintf(stderr,"m2_strip=rejected\n");
            return;
        }
        auto path=directory+L"\\frame-"+std::to_wstring(frame)+L".rgb";
        HANDLE file=CreateFileW(path.c_str(),GENERIC_WRITE,0,nullptr,CREATE_NEW,FILE_ATTRIBUTE_NORMAL,nullptr);
        if (file==INVALID_HANDLE_VALUE) throw std::runtime_error("lab create");
        DWORD written=0;
        bool ok=WriteFile(file,bytes.data(),DWORD(bytes.size()),&written,nullptr)!=0;
        if (!CloseHandle(file) || !ok || written!=bytes.size()) throw std::runtime_error("lab write");
        ++saved;
        fprintf(stderr,"m2_strip=%lld\n",(long long)frame);
    }
};
static Lab lab;
}
