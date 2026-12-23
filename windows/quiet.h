#pragma once
// Keeps the sound outputs of this computer muted while the pipe in stdin stays open. The capture
// reads the sound before the mute, so the viewer still hears it.
#include <mmdeviceapi.h>
#include <endpointvolume.h>
#include <functiondiscoverykeys_devpkey.h>
#include <fstream>
#include <set>
#include <string>
#include <vector>

namespace quiet_detail {
using Microsoft::WRL::ComPtr;

// Outputs that were on and that we muted, one id per line. It is written before each mute and
// survives a power cut, because Windows remembers the mute.
struct Ledger {
    std::wstring path;
    std::vector<std::wstring> ids;
    void load(){
        std::wifstream in(path.c_str());
        for(std::wstring line;std::getline(in,line);)if(!line.empty()&&line.size()<512)ids.push_back(line);
    }
    bool save()const{
        if(ids.empty())return DeleteFileW(path.c_str())||GetLastError()==ERROR_FILE_NOT_FOUND;
        std::string text;
        for(const auto&id:ids){for(wchar_t c:id)text+=c<128?char(c):'?';text+='\n';}
        HANDLE file=CreateFileW(path.c_str(),GENERIC_WRITE,0,nullptr,CREATE_ALWAYS,FILE_ATTRIBUTE_NORMAL,nullptr);
        if(file==INVALID_HANDLE_VALUE)return false;
        DWORD done=0;
        const bool ok=WriteFile(file,text.data(),DWORD(text.size()),&done,nullptr)&&done==text.size()&&FlushFileBuffers(file);
        CloseHandle(file);
        return ok;
    }
};

static bool volume(IMMDevice* device,ComPtr<IAudioEndpointVolume>& out){
    return SUCCEEDED(device->Activate(__uuidof(IAudioEndpointVolume),CLSCTX_ALL,nullptr,
        reinterpret_cast<void**>(out.GetAddressOf())));
}

// An output that is unplugged now stays in the list for the next time.
static void restore(IMMDeviceEnumerator* devices,Ledger& ledger){
    std::vector<std::wstring> left;
    for(const auto&id:ledger.ids){
        ComPtr<IMMDevice> device;ComPtr<IAudioEndpointVolume> level;
        const HRESULT found=devices->GetDevice(id.c_str(),&device);
        if(found==HRESULT_FROM_WIN32(ERROR_NOT_FOUND)||found==E_INVALIDARG)continue;
        if(FAILED(found)||!volume(device.Get(),level)||FAILED(level->SetMute(FALSE,nullptr)))left.push_back(id);
    }
    ledger.ids.swap(left);
    ledger.save();
}

static bool named(IMMDevice* device,const wchar_t* name){
    ComPtr<IPropertyStore> store;PROPVARIANT value;PropVariantInit(&value);
    const bool same=SUCCEEDED(device->OpenPropertyStore(STGM_READ,&store))&&
        SUCCEEDED(store->GetValue(PKEY_Device_FriendlyName,&value))&&
        value.vt==VT_LPWSTR&&value.pwszVal&&!wcscmp(value.pwszVal,name);
    PropVariantClear(&value);
    return same;
}

// Each output is muted once: the person can turn one back on during the session.
static void mute(IMMDeviceEnumerator* devices,const wchar_t* keep,std::set<std::wstring>& seen,Ledger& ledger){
    ComPtr<IMMDeviceCollection> all;UINT count=0;
    if(FAILED(devices->EnumAudioEndpoints(eRender,DEVICE_STATE_ACTIVE,&all))||FAILED(all->GetCount(&count)))return;
    for(UINT i=0;i<count;++i){
        ComPtr<IMMDevice> device;LPWSTR raw=nullptr;
        if(FAILED(all->Item(i,&device))||FAILED(device->GetId(&raw)))continue;
        const std::wstring id=raw;CoTaskMemFree(raw);
        if(!seen.insert(id).second||(keep&&*keep&&named(device.Get(),keep)))continue;
        ComPtr<IAudioEndpointVolume> level;BOOL muted=TRUE;
        if(!volume(device.Get(),level)||FAILED(level->GetMute(&muted))||muted)continue;
        ledger.ids.push_back(id);
        if(!ledger.save()||FAILED(level->SetMute(TRUE,nullptr))){ledger.ids.pop_back();ledger.save();}
    }
}
}

static int quiet(const char* command){
    using namespace quiet_detail;
    const wchar_t* path=_wgetenv(L"STREAM_QUIET_LEDGER");
    if(!path||!*path)return 10;
    if(FAILED(CoInitializeEx(nullptr,COINIT_MULTITHREADED)))return 11;
    ComPtr<IMMDeviceEnumerator> devices;
    if(FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator),nullptr,CLSCTX_ALL,IID_PPV_ARGS(&devices))))return 12;
    Ledger ledger;ledger.path=path;
    ledger.load();
    restore(devices.Get(),ledger);
    if(!strcmp(command,"restore"))return 0;
    auto pipe=GetStdHandle(STD_INPUT_HANDLE);
    if(!pipe||GetFileType(pipe)!=FILE_TYPE_PIPE)return 13;
    // The microphone of the viewer plays on this one, and programs here record it.
    const wchar_t* keep=_wgetenv(L"STREAM_MIC_RETURN");
    std::set<std::wstring> seen;
    mute(devices.Get(),keep,seen,ledger);
    puts("READY");fflush(stdout);
    for(unsigned turn=1;;++turn){
        DWORD available=0;
        if(!PeekNamedPipe(pipe,nullptr,0,nullptr,&available,nullptr)||available)break;
        Sleep(50);
        // A headset that is plugged in later must stay silent too.
        if(turn%20==0)mute(devices.Get(),keep,seen,ledger);
    }
    restore(devices.Get(),ledger);
    return 0;
}
