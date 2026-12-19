#pragma once
#include <string>
#include <windows.h>
inline std::string channel(){
    auto key=getenv("STREAM_ENGINE_KEY");
    if(!key||strlen(key)!=32||strspn(key,"0123456789abcdef")!=32)return {};
    return std::string("\\\\.\\pipe\\StreamFrame-")+key;
}
inline int relay(int seconds){
    auto name=channel();
    auto value=getenv("STREAM_HWND");
    if(name.empty()||!value)return 8;
    DWORD owner=0;
    GetWindowThreadProcessId((HWND)_strtoui64(value,nullptr,10),&owner);
    if(!owner)return 8;
    HANDLE pipe=CreateNamedPipeA(name.c_str(),PIPE_ACCESS_INBOUND|FILE_FLAG_FIRST_PIPE_INSTANCE,
      PIPE_TYPE_BYTE|PIPE_WAIT|PIPE_REJECT_REMOTE_CLIENTS,1,0,131072,0,nullptr);
    if(pipe==INVALID_HANDLE_VALUE)return 9;
    if(!ConnectNamedPipe(pipe,nullptr)&&GetLastError()!=ERROR_PIPE_CONNECTED)return 10;
    ULONG pid=0;
    if(!GetNamedPipeClientProcessId(pipe,&pid)||pid!=owner)return 11;
    ULONGLONG start=GetTickCount64();
    unsigned char block[32768];
    auto read=[&](void* data,DWORD len){
        for(DWORD done=0,n;done<len;done+=n)
            if(!ReadFile(pipe,(char*)data+done,len-done,&n,nullptr)||!n)return false;
        return true;
    };
    fputc(1,stdout);
    unsigned count=0;
    do{
        DWORD size=0;
        if(!read(&size,4)||!size||size>8388608)return 12;
        if(fwrite(&size,4,1,stdout)!=1)return 13;
        for(DWORD left=size,n;left;left-=n){
            n=left>sizeof(block)?sizeof(block):left;
            if(!read(block,n)||fwrite(block,1,n,stdout)!=n)return 14;
        }
        if(fflush(stdout))return 15;
        ++count;
    }while(!seconds||GetTickCount64()-start<seconds*1000ULL);
    fprintf(stderr,"engine_frames=%u\n",count);
    CloseHandle(pipe);
    return 0;
}
