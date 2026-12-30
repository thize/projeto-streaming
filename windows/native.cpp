// Native video bridge for the isolated Rust player process (Windows x64).
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <mmsystem.h>
#include <dxgi1_5.h>
#include <d3d11.h>
#include <d3dcompiler.h>
#include <wrl/client.h>
#pragma comment(lib,"winmm.lib")
#include <atomic>
#include <algorithm>
#include <cmath>
#include <chrono>
#include <mutex>
#include <condition_variable>
#include <thread>
#include <utility>
#include <vector>
#include <cstdio>
#include <cstring>
#include <stdexcept>
#include <fcntl.h>
#include <io.h>
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/hwcontext_d3d11va.h>
#include <libavutil/pixdesc.h>
}
using Microsoft::WRL::ComPtr;
using Clock=std::chrono::steady_clock;
#include "metrics.h"
#include "player_input.h"
#include "decode_retry.h"

static void check(HRESULT hr,const char *where){
    if(FAILED(hr)){fprintf(stderr,"%s %08lx\n",where,hr);throw std::runtime_error(where);}
}
#define DX(call) check((call),#call)
#ifdef STREAM_DXGI_LAB
#include "dxgi_lab.h"
#endif
static void avcheck(int rc,const char* where){
    if(rc<0){char msg[160]{};av_strerror(rc,msg,sizeof(msg));fprintf(stderr,"%s: %s\n",where,msg);throw std::runtime_error(where);}
}
static bool isSupportedSwPixFmt(AVPixelFormat fmt){
    switch(fmt){
        case AV_PIX_FMT_NV12:
        case AV_PIX_FMT_P010LE:
        case AV_PIX_FMT_YUV420P:
        case AV_PIX_FMT_YUVJ420P:
        case AV_PIX_FMT_YUV422P:
        case AV_PIX_FMT_YUVJ422P:
        case AV_PIX_FMT_YUV444P:
        case AV_PIX_FMT_YUVJ444P:
        case AV_PIX_FMT_YUV420P10LE:
        case AV_PIX_FMT_YUV422P10LE:
        case AV_PIX_FMT_YUV444P10LE:
        case AV_PIX_FMT_BGRA:
        case AV_PIX_FMT_RGBA:
            return true;
        default:
            return false;
    }
}
static bool isSwYuvFormat(int fmt){
    return fmt==AV_PIX_FMT_YUV444P||fmt==AV_PIX_FMT_YUVJ444P||
           fmt==AV_PIX_FMT_YUV420P||fmt==AV_PIX_FMT_YUVJ420P||
           fmt==AV_PIX_FMT_NV12;
}
static const char* swYuvName(int fmt){
    switch(fmt){
        case AV_PIX_FMT_YUV444P:
        case AV_PIX_FMT_YUVJ444P: return "yuv444p";
        case AV_PIX_FMT_YUV420P:
        case AV_PIX_FMT_YUVJ420P: return "yuv420p";
        case AV_PIX_FMT_NV12: return "nv12";
        default: return "unknown";
    }
}
struct Input;
static AVPixelFormat selectFormat(AVCodecContext* ctx,const AVPixelFormat *p);

// In place of a frame size: the network dropped. Matches NOTICE_LOST in desktop/src/player.rs.
static constexpr unsigned kLinkLost=0x80000001u;
// The computer cannot capture its screen. Matches NOTICE_CAPTURE there.
static constexpr unsigned kCaptureLost=0x80000002u;
// A message of the cursor channel follows: its size and body. Matches NOTICE_CURSOR there.
static constexpr unsigned kHostCursor=0x80000003u;
// A short notice, with its code in the low byte. Matches NOTICE_QUICK there.
static constexpr unsigned kQuickNotice=0x80000100u;
static constexpr UINT WM_APP_HOST_CURSOR=WM_APP+12;

// Matches `Notice` in desktop/src/notice.rs.
static const wchar_t* quickNotice(unsigned code){
    switch(code){
        case 16: return L"Grande demais para copiar (limite de 3,9 MB)";
        case 17: return L"Só dá para copiar um arquivo por vez";
        case 18: return L"Atualize o Stream no outro computador para copiar textos grandes";
        case 19: return L"Microfone desconectado";
        case 20: return L"Microfone de volta";
        default: return nullptr;
    }
}

// Cursor messages go from the reading thread to the window thread. They wait here for a window.
struct CursorInbox {
    std::mutex lock;
    std::vector<std::vector<uint8_t>> pending;
    HWND window=nullptr;
    void put(std::vector<uint8_t> message){
        std::lock_guard guard(lock);
        pending.push_back(std::move(message));
        if(window)PostMessageW(window,WM_APP_HOST_CURSOR,0,0);
    }
    void attach(HWND h){
        std::lock_guard guard(lock);
        window=h;
        if(!pending.empty())PostMessageW(h,WM_APP_HOST_CURSOR,0,0);
    }
    std::vector<std::vector<uint8_t>> take(){
        std::lock_guard guard(lock);
        return std::exchange(pending,{});
    }
};
static CursorInbox cursorInbox;

struct Input {
    std::atomic<bool> linkLost{false};
    std::atomic<bool> captureLost{false};
    std::atomic<unsigned> notice{0};
    AVFormatContext* file=nullptr;
    AVBufferRef *device=nullptr;
    AVCodecContext *codec=nullptr;
    AVPacket *packet=av_packet_alloc();
    int video=-1;
    std::atomic<int> codecId{0};
    std::atomic<bool> deviceReady{false};
    std::atomic<bool> softwareFallback{false};
    bool raw=false;
    int64_t sequence=0;
    bool trace=getenv("STREAM_TRACE")!=nullptr;
    bool exact(void* p,int size){
        int offset=0;
        while(offset<size){
            int n=_read(0,(char*)p+offset,size-offset);
            if(n==0&&!offset)return false;
            if(n<=0)throw std::runtime_error("truncated RAW1");
            offset+=n;
        }
        return true;
    }
    bool readCursor(){
        unsigned size=0;
        if(!exact(&size,4)||size>300000)return false;
        std::vector<uint8_t> message(size);
        if(size&&!exact(message.data(),int(size)))return false;
        cursorInbox.put(std::move(message));
        return true;
    }
    int readPacket(){
        if(!raw)return av_read_frame(file,packet);
        unsigned n=0;
        bool quick=false;
        do{
            if(!exact(&n,4))return AVERROR_EOF;
            quick=(n&~0xffu)==kQuickNotice;
            if(quick)notice.store(n&0xffu,std::memory_order_release);
            if(n==kLinkLost)linkLost.store(true,std::memory_order_release);
            if(n==kCaptureLost)captureLost.store(true,std::memory_order_release);
            if(n==kHostCursor&&!readCursor())return AVERROR_INVALIDDATA;
        }while(n==kLinkLost||n==kCaptureLost||n==kHostCursor||quick);
        if(!n||n>8388608)return AVERROR_INVALIDDATA;
        avcheck(av_new_packet(packet,n),"RAW1 allocation");
        if(!exact(packet->data,n))return AVERROR_INVALIDDATA;
        packet->stream_index=0;
        packet->pts=++sequence;
        if(trace)fprintf(stderr,"RX %lld %.7f\n",(long long)sequence,std::chrono::duration<double>(Clock::now().time_since_epoch()).count());
        return 0;
    }
    bool reopenSoftware(const char* reason){
        int cid=codecId.load(std::memory_order_relaxed);
        if(!cid)return false;
        const AVCodec* swDec=nullptr;
        if(cid==AV_CODEC_ID_AV1){
            swDec=avcodec_find_decoder_by_name("libdav1d");
            if(!swDec)swDec=avcodec_find_decoder(AV_CODEC_ID_AV1);
        }else{
            swDec=avcodec_find_decoder(static_cast<AVCodecID>(cid));
        }
        if(!swDec)return false;
        AVCodecContext* next=avcodec_alloc_context3(swDec);
        if(!next)return false;
        if(!raw&&file&&video>=0){
            if(avcodec_parameters_to_context(next,file->streams[video]->codecpar)<0){
                avcodec_free_context(&next);
                return false;
            }
        }
        next->opaque=this;
        next->thread_count=4;
        next->max_pixels=8192LL*4320;
        next->flags|=AV_CODEC_FLAG_LOW_DELAY;
        if(avcodec_open2(next,swDec,nullptr)<0){
            avcodec_free_context(&next);
            return false;
        }
        avcodec_free_context(&codec);
        codec=next;
        softwareFallback.store(true,std::memory_order_release);
        fprintf(stderr,"decoder_fallback=software codec=%s reason=%s\n",
            avcodec_get_name(static_cast<AVCodecID>(cid)),reason?reason:"unknown");
        fflush(stderr);
        return true;
    }
    void open(bool mkv){
        if(!packet)throw std::bad_alloc();
        const AVCodec* decoder=nullptr;
        raw=getenv("STREAM_RAW_INPUT")!=nullptr;
        // Initialize the GPU while the sender is still preparing the stream.
        avcheck(av_hwdevice_ctx_create(&device,AV_HWDEVICE_TYPE_D3D11VA,nullptr,nullptr,0),"D3D11VA");
        deviceReady.store(true,std::memory_order_release);
        if(getenv("STREAM_READY_PIPE") && _write(1,"R",1)!=1)
            throw std::runtime_error("video readiness");
        if(raw){
            unsigned char id=0;
            if(!exact(&id,1)||id<1||id>3)throw std::runtime_error("RAW1 codec");
            video=0;
            decoder=id==3?avcodec_find_decoder_by_name("av1"):avcodec_find_decoder(id==1?AV_CODEC_ID_H264:AV_CODEC_ID_HEVC);
            if(!decoder&&id==3)decoder=avcodec_find_decoder(AV_CODEC_ID_AV1);
            if(!decoder)throw std::runtime_error("RAW1 decoder");
            codecId.store(id==3?AV_CODEC_ID_AV1:(id==1?AV_CODEC_ID_H264:AV_CODEC_ID_HEVC),std::memory_order_relaxed);
            codec=avcodec_alloc_context3(decoder);
            if(!codec)throw std::bad_alloc();
        }else{
            AVDictionary* opts=nullptr;
            av_dict_set(&opts,"protocol_whitelist","pipe",0);
            const char* directEnv=getenv("STREAM_DIRECT_TS");
            const bool direct=!mkv && directEnv && !std::strcmp(directEnv,"1");
            if(direct)fprintf(stderr,"direct_ts=1\n");
            av_dict_set(&opts,"probesize",direct?"4096":"65536",0);
            const bool quick=!mkv&&!getenv("STREAM_FULL_PROBE");
            av_dict_set(&opts,"analyzeduration",direct||quick?"1":"100000",0);
            if(quick)av_dict_set(&opts,"fpsprobesize","0",0);
            int result=avformat_open_input(&file,"pipe:0",av_find_input_format(mkv?"matroska":"mpegts"),&opts);
            av_dict_free(&opts);avcheck(result,"open");
            // RAU1 carries one complete H.264 access unit per PES on an ordered stream.
            if(direct)file->flags|=AVFMT_FLAG_NOPARSE|AVFMT_FLAG_NOFILLIN;
            avcheck(avformat_find_stream_info(file,nullptr),"stream info");
            video=av_find_best_stream(file,AVMEDIA_TYPE_VIDEO,-1,-1,&decoder,0);
            avcheck(video,"find video");
            auto params=file->streams[video]->codecpar;
            if(params->codec_id!=AV_CODEC_ID_H264&&params->codec_id!=AV_CODEC_ID_HEVC&&params->codec_id!=AV_CODEC_ID_AV1)
                throw std::runtime_error("unsupported codec");
            codecId.store(params->codec_id,std::memory_order_relaxed);
            if(params->codec_id==AV_CODEC_ID_AV1){
                const AVCodec* av1Hw=avcodec_find_decoder_by_name("av1");
                if(av1Hw)decoder=av1Hw;
            }
            if(!decoder)throw std::runtime_error("decoder missing");
            codec=avcodec_alloc_context3(decoder);
            if(!codec)throw std::bad_alloc();
            avcheck(avcodec_parameters_to_context(codec,params),"params");
        }

        codec->opaque=this;
        codec->hw_device_ctx=av_buffer_ref(device);
        if(!codec->hw_device_ctx)throw std::bad_alloc();
        codec->get_format=selectFormat;
        codec->thread_count=1;
        codec->max_pixels=8192LL*4320;
        codec->flags|=AV_CODEC_FLAG_LOW_DELAY;
        codec->extra_hw_frames=3;
        int openRc=avcodec_open2(codec,decoder,nullptr);
        if(openRc<0){
            if(!reopenSoftware("hw_open_failed")){
                avcheck(openRc,"decoder");
            }
        }
    }
    ~Input(){
        av_packet_free(&packet);avcodec_free_context(&codec);
        avformat_close_input(&file);av_buffer_unref(&device);
    }
};

static AVPixelFormat selectFormat(AVCodecContext* ctx,const AVPixelFormat *p){
    Input* in=ctx?reinterpret_cast<Input*>(ctx->opaque):nullptr;
    bool forceSw=in&&in->softwareFallback.load(std::memory_order_acquire);
    if(!forceSw){
        for(const AVPixelFormat* q=p;*q!=AV_PIX_FMT_NONE;++q){
            if(*q==AV_PIX_FMT_D3D11)return *q;
        }
    }
    for(const AVPixelFormat* q=p;*q!=AV_PIX_FMT_NONE;++q){
        if(isSupportedSwPixFmt(*q)){
            if(in&&!in->softwareFallback.exchange(true,std::memory_order_acq_rel)){
                const char* fmtName=av_get_pix_fmt_name(*q);
                fprintf(stderr,"decoder_fallback=software codec=%s pix_fmt=%s\n",
                    avcodec_get_name(ctx?ctx->codec_id:AV_CODEC_ID_NONE),
                    fmtName?fmtName:"unknown");
                fflush(stderr);
            }
            return *q;
        }
    }
    for(const AVPixelFormat* q=p;*q!=AV_PIX_FMT_NONE;++q){
        const AVPixFmtDescriptor* d=av_pix_fmt_desc_get(*q);
        if(d&&!(d->flags&AV_PIX_FMT_FLAG_HWACCEL))return *q;
    }
    return AV_PIX_FMT_NONE;
}

struct Mailbox {
    std::mutex lock;
    std::condition_variable wake;
    HANDLE frameEvent=CreateEventW(nullptr,FALSE,FALSE,nullptr);
    unsigned firstSecondDrops=0;
    Clock::time_point origin=Clock::now();
    AVFrame* latest=nullptr;
    Clock::time_point ready;
    std::atomic_bool done=false,failed=false;
    std::atomic_bool softwareDecode=false;
    std::atomic_bool wantKeyframe=false;
    std::atomic<unsigned> decodeErrors{0};
    std::atomic<unsigned> consecutiveErrors{0};
    unsigned decoded=0;
    std::atomic<unsigned> drops{0};
    void put(AVFrame* f){
        std::lock_guard guard(lock);
        if(latest){av_frame_free(&latest);++drops;if(Clock::now()-origin<std::chrono::seconds(1))++firstSecondDrops;}
        latest=f;ready=Clock::now();++decoded;wake.notify_one();
        if(frameEvent)SetEvent(frameEvent);
    }
    void finish(){
        std::lock_guard guard(lock);
        done=true;wake.notify_one();
        if(frameEvent)SetEvent(frameEvent);
    }
    AVFrame* tryTake(Clock::time_point& time){
        std::lock_guard guard(lock);
        auto f=latest;latest=nullptr;time=ready;return f;
    }
    AVFrame* take(Clock::time_point& time){
        std::unique_lock guard(lock);
        wake.wait_for(guard,std::chrono::milliseconds(15),[&]{return latest||done.load();});
        auto f=latest;latest=nullptr;time=ready;return f;
    }
    ~Mailbox(){
        av_frame_free(&latest);
        if(frameEvent)CloseHandle(frameEvent);
    }
};

static void decode(Input& input,Mailbox& box){
    try{
        input.open(getenv("STREAM_CONTAINER_MKV")!=nullptr);
        if(input.softwareFallback.load(std::memory_order_acquire)){
            box.softwareDecode.store(true,std::memory_order_relaxed);
        }
        int sendErrs=0,recvErrs=0,consecutiveErrs=0;
        HwRetry hw;
        auto hwError=[&](const char* reason){
            if(input.softwareFallback.load(std::memory_order_acquire))return;
            box.wantKeyframe.store(true,std::memory_order_release);
            if(hw.error()&&input.reopenSoftware(reason)){
                box.softwareDecode.store(true,std::memory_order_relaxed);
                sendErrs=recvErrs=consecutiveErrs=0;
                box.consecutiveErrors.store(0,std::memory_order_relaxed);
            }
        };
        for(;;){
            int rc=input.readPacket();
            bool eof=rc==AVERROR_EOF;
            if(!eof){
                avcheck(rc,"read packet");
                if(input.packet->stream_index!=input.video){av_packet_unref(input.packet);continue;}
            }
            auto start=Clock::now();
            const int codec=input.codecId.load(std::memory_order_relaxed);
            const bool keyframe=!eof&&((input.packet->flags&AV_PKT_FLAG_KEY)||
                isKeyframeUnit(codec==AV_CODEC_ID_H264?1:codec==AV_CODEC_ID_HEVC?2:3,
                               input.packet->data,size_t(input.packet->size)));
            hw.submit(keyframe);
            rc=avcodec_send_packet(input.codec,eof?nullptr:input.packet);
            av_packet_unref(input.packet);
            if(rc<0&&rc!=AVERROR_EOF){
                ++consecutiveErrs;
                box.decodeErrors.fetch_add(1,std::memory_order_relaxed);
                box.consecutiveErrors.store(unsigned(consecutiveErrs),std::memory_order_relaxed);
                if(++sendErrs<=5){
                    char msg[160]{};av_strerror(rc,msg,sizeof(msg));
                    fprintf(stderr,"decode transient submit: %s\n",msg);
                }
                hwError("d3d11va_submit_error");
                continue;
            }
            sendErrs=0;
            for(;;){
                AVFrame* f=av_frame_alloc();
                if(!f)throw std::bad_alloc();
                rc=avcodec_receive_frame(input.codec,f);
                if(rc<0){
                    av_frame_free(&f);
                    if(rc==AVERROR(EAGAIN)||rc==AVERROR_EOF)break;
                    ++consecutiveErrs;
                    box.decodeErrors.fetch_add(1,std::memory_order_relaxed);
                    box.consecutiveErrors.store(unsigned(consecutiveErrs),std::memory_order_relaxed);
                    if(++recvErrs<=5){
                        char msg[160]{};av_strerror(rc,msg,sizeof(msg));
                        fprintf(stderr,"decode transient receive: %s\n",msg);
                    }
                    hwError("d3d11va_receive_error");
                    break;
                }
                recvErrs=0;
                if(f->width<=0||f->height<=0||
                   (f->format!=AV_PIX_FMT_D3D11&&!isSupportedSwPixFmt(static_cast<AVPixelFormat>(f->format)))){
                    av_frame_free(&f);continue;
                }
                consecutiveErrs=0;
                box.consecutiveErrors.store(0,std::memory_order_relaxed);
                if(f->format!=AV_PIX_FMT_D3D11){
                    box.softwareDecode.store(true,std::memory_order_relaxed);
                }else{
                    hw.picture();
                }
                if(keyframe)box.wantKeyframe.store(false,std::memory_order_release);
                if(input.trace)fprintf(stderr,"DEC %lld %.7f\n",(long long)f->pts,std::chrono::duration<double>(Clock::now().time_since_epoch()).count());
                if(metrics.enabled||metrics.visible)metrics.recordDecode(start);
                box.put(f);
            }
            if(eof)break;
        }
    }catch(const std::exception& ex){fprintf(stderr,"decode: %s\n",ex.what());box.failed=true;}
    box.finish();
}

static inline uint8_t clampByte(int v){
    return static_cast<uint8_t>(v<0?0:(v>255?255:v));
}

static bool convertFrameToBgra(const AVFrame* f,std::vector<uint8_t>& out){
    if(!f||f->width<=0||f->height<=0)return false;
    const int w=f->width,h=f->height;
    out.resize(size_t(w)*size_t(h)*4);
    const auto fmt=static_cast<AVPixelFormat>(f->format);
    if(fmt==AV_PIX_FMT_BGRA){
        for(int y=0;y<h;++y){
            std::memcpy(out.data()+size_t(y)*size_t(w)*4,f->data[0]+size_t(y)*f->linesize[0],size_t(w)*4);
        }
        return true;
    }
    if(fmt==AV_PIX_FMT_RGBA){
        for(int y=0;y<h;++y){
            const uint8_t* src=f->data[0]+size_t(y)*f->linesize[0];
            uint8_t* dst=out.data()+size_t(y)*size_t(w)*4;
            for(int x=0;x<w;++x){
                dst[x*4+0]=src[x*4+2];
                dst[x*4+1]=src[x*4+1];
                dst[x*4+2]=src[x*4+0];
                dst[x*4+3]=255;
            }
        }
        return true;
    }
    const bool bt709=(f->colorspace==AVCOL_SPC_BT709||(f->colorspace==AVCOL_SPC_UNSPECIFIED&&h>=720));
    const bool fullRange=(f->color_range==AVCOL_RANGE_JPEG||
                          fmt==AV_PIX_FMT_YUVJ420P||fmt==AV_PIX_FMT_YUVJ422P||fmt==AV_PIX_FMT_YUVJ444P);
    auto writeYuv=[bt709,fullRange](uint8_t* dst,int yv,int uv,int vv){
        int r,g,b;
        int d=uv-128,e=vv-128;
        if(fullRange){
            if(bt709){
                r=(256*yv+403*e+128)>>8;
                g=(256*yv-48*d-120*e+128)>>8;
                b=(256*yv+475*d+128)>>8;
            }else{
                r=(256*yv+359*e+128)>>8;
                g=(256*yv-88*d-183*e+128)>>8;
                b=(256*yv+454*d+128)>>8;
            }
        }else{
            int c=yv-16;
            if(bt709){
                r=(298*c+459*e+128)>>8;
                g=(298*c-55*d-136*e+128)>>8;
                b=(298*c+541*d+128)>>8;
            }else{
                r=(298*c+409*e+128)>>8;
                g=(298*c-100*d-208*e+128)>>8;
                b=(298*c+516*d+128)>>8;
            }
        }
        dst[0]=clampByte(b);
        dst[1]=clampByte(g);
        dst[2]=clampByte(r);
        dst[3]=255;
    };

    if(fmt==AV_PIX_FMT_NV12){
        for(int y=0;y<h;++y){
            const uint8_t* py=f->data[0]+size_t(y)*f->linesize[0];
            const uint8_t* puv=f->data[1]+size_t(y>>1)*f->linesize[1];
            uint8_t* dst=out.data()+size_t(y)*size_t(w)*4;
            for(int x=0;x<w;++x){
                int ci=(x>>1)*2;
                writeYuv(dst+x*4,py[x],puv[ci],puv[ci+1]);
            }
        }
        return true;
    }
    if(fmt==AV_PIX_FMT_P010LE){
        for(int y=0;y<h;++y){
            const auto* py=reinterpret_cast<const uint16_t*>(f->data[0]+size_t(y)*f->linesize[0]);
            const auto* puv=reinterpret_cast<const uint16_t*>(f->data[1]+size_t(y>>1)*f->linesize[1]);
            uint8_t* dst=out.data()+size_t(y)*size_t(w)*4;
            for(int x=0;x<w;++x){
                int ci=(x>>1)*2;
                writeYuv(dst+x*4,py[x]>>8,puv[ci]>>8,puv[ci+1]>>8);
            }
        }
        return true;
    }
    if(fmt==AV_PIX_FMT_YUV420P||fmt==AV_PIX_FMT_YUVJ420P||
       fmt==AV_PIX_FMT_YUV422P||fmt==AV_PIX_FMT_YUVJ422P||
       fmt==AV_PIX_FMT_YUV444P||fmt==AV_PIX_FMT_YUVJ444P){
        const int sx=(fmt==AV_PIX_FMT_YUV444P||fmt==AV_PIX_FMT_YUVJ444P)?0:1;
        const int sy=(fmt==AV_PIX_FMT_YUV420P||fmt==AV_PIX_FMT_YUVJ420P)?1:0;
        for(int y=0;y<h;++y){
            const uint8_t* py=f->data[0]+size_t(y)*f->linesize[0];
            const uint8_t* pu=f->data[1]+size_t(y>>sy)*f->linesize[1];
            const uint8_t* pv=f->data[2]+size_t(y>>sy)*f->linesize[2];
            uint8_t* dst=out.data()+size_t(y)*size_t(w)*4;
            for(int x=0;x<w;++x){
                writeYuv(dst+x*4,py[x],pu[x>>sx],pv[x>>sx]);
            }
        }
        return true;
    }
    if(fmt==AV_PIX_FMT_YUV420P10LE||fmt==AV_PIX_FMT_YUV422P10LE||fmt==AV_PIX_FMT_YUV444P10LE){
        const int sx=(fmt==AV_PIX_FMT_YUV444P10LE)?0:1;
        const int sy=(fmt==AV_PIX_FMT_YUV420P10LE)?1:0;
        for(int y=0;y<h;++y){
            const auto* py=reinterpret_cast<const uint16_t*>(f->data[0]+size_t(y)*f->linesize[0]);
            const auto* pu=reinterpret_cast<const uint16_t*>(f->data[1]+size_t(y>>sy)*f->linesize[1]);
            const auto* pv=reinterpret_cast<const uint16_t*>(f->data[2]+size_t(y>>sy)*f->linesize[2]);
            uint8_t* dst=out.data()+size_t(y)*size_t(w)*4;
            for(int x=0;x<w;++x){
                writeYuv(dst+x*4,py[x]>>2,pu[x>>sx]>>2,pv[x>>sx]>>2);
            }
        }
        return true;
    }
    return false;
}

static void resizeActiveOutput();
// Watching without touching the keyboard counts as idle for Windows. The request belongs to this
// thread and ends with it.
static void keepDisplayAwake(bool on){
    SetThreadExecutionState(ES_CONTINUOUS|(on?ES_DISPLAY_REQUIRED|ES_SYSTEM_REQUIRED:0));
}
static LRESULT CALLBACK windowProc(HWND h,UINT msg,WPARAM w,LPARAM l){
#ifdef STREAM_DXGI_LAB
    if(m2::lab.key(h,msg,w,l))return 0;
#endif
    if(msg==WM_SIZE){
        keepDisplayAwake(w!=SIZE_MINIMIZED);
        if(w==SIZE_MINIMIZED){
            controls.event(h,msg,w,l);
            return 0;
        }
        resizeActiveOutput();
        controls.event(h,msg,w,l);
        controls.layoutToast(h);
        return 0;
    }
    if(msg==WM_DPICHANGED){
        if(const RECT* suggested=reinterpret_cast<const RECT*>(l)){
            SetWindowPos(h,nullptr,suggested->left,suggested->top,
                suggested->right-suggested->left,suggested->bottom-suggested->top,
                SWP_NOZORDER|SWP_NOACTIVATE);
        }
        return 0;
    }
    if(msg==WM_SETCURSOR && !controls.pausedState.load(std::memory_order_acquire) &&
       controls.setCapturedCursor(h,LOWORD(l))){
        return TRUE;
    }
    if(msg==WM_APP_HOST_CURSOR){
        for(const auto& message:cursorInbox.take())controls.hostCursorMessage(h,message.data(),message.size());
        return 0;
    }
    if(msg==WM_CTLCOLORSTATIC){
        if(auto br=metrics.colorStatic(reinterpret_cast<HDC>(w),reinterpret_cast<HWND>(l)))return br;
        if(auto br=controls.colorStatic(reinterpret_cast<HDC>(w),reinterpret_cast<HWND>(l)))return br;
    }
    if(msg==WM_APP_DRAIN_KEYS){
        controls.drainHookKeys();
        return 0;
    }
    if(msg==WM_APP_LOCAL_ACTION){
        controls.drainHookKeys();
        controls.handleLocalAction(h,w);
        return 0;
    }
    if(!controls.desktop&&(msg==WM_KEYDOWN||msg==WM_SYSKEYDOWN)&&!(l&(1L<<30))&&
       (GetKeyState(VK_CONTROL)&0x8000)&&(GetKeyState(VK_SHIFT)&0x8000)&&(GetKeyState(VK_MENU)&0x8000)&&
       !(GetKeyState(VK_LWIN)&0x8000)&&!(GetKeyState(VK_RWIN)&0x8000)){
        if(w=='O'){metrics.toggle(h);return 0;}
        if(w=='X'||w=='F'){if(onFullscreenToggle)onFullscreenToggle(h);return 0;}
        if(controls.enabled&&(w=='Z'||w=='M'||w=='Q')){
            controls.event(h,msg,w,l);
            return 0;
        }
    }
    controls.event(h,msg,w,l);
    if(controls.desktop&&!controls.pausedState.load(std::memory_order_acquire)&&
       (msg==WM_SYSKEYDOWN||msg==WM_SYSKEYUP||msg==WM_SYSCHAR))return 0;
    if(msg==WM_CLOSE||(!controls.desktop&&msg==WM_KEYDOWN&&w==VK_ESCAPE)){
        controls.releaseMouse(h);
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h,msg,w,l);
}
struct Output;
static Output *gOutput=nullptr;
struct DeviceLock{
    AVD3D11VADeviceContext* d;
    explicit DeviceLock(AVD3D11VADeviceContext* p):d(p){d->lock(d->lock_ctx);}
    ~DeviceLock(){d->unlock(d->lock_ctx);}
};
struct SwYuvRenderer {
    struct alignas(16) Params {
        float fullRange;
        float bt709;
        float pad0;
        float pad1;
    };
    ComPtr<ID3D11VertexShader> vs;
    ComPtr<ID3D11PixelShader> psPlanar;
    ComPtr<ID3D11PixelShader> psNv12;
    ComPtr<ID3D11SamplerState> sampler;
    ComPtr<ID3D11Buffer> cbuf;
    ComPtr<ID3D11RenderTargetView> rtv;
    ComPtr<ID3D11Texture2D> texY,texU,texV;
    ComPtr<ID3D11ShaderResourceView> srvY,srvU,srvV;
    unsigned texW=0,texH=0;
    int texFmt=AV_PIX_FMT_NONE;
    bool shadersReady=false;

    void releaseTarget(){ rtv.Reset(); }

    void ensureShaders(ID3D11Device* dev){
        if(shadersReady)return;
        static const char* hlsl=
            "cbuffer Params : register(b0) { float fullRange; float bt709; float2 pad; };\n"
            "Texture2D<float> texY : register(t0);\n"
            "Texture2D<float> texU : register(t1);\n"
            "Texture2D<float> texV : register(t2);\n"
            "Texture2D<float2> texUV : register(t1);\n"
            "SamplerState smp : register(s0);\n"
            "struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };\n"
            "VSOut VSMain(uint id : SV_VertexID) {\n"
            "  VSOut o;\n"
            "  o.uv = float2((id << 1) & 2, id & 2);\n"
            "  o.pos = float4(o.uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);\n"
            "  return o;\n"
            "}\n"
            "float4 yuvToRgba(float y, float u, float v) {\n"
            "  float yy = lerp((y - 16.0/255.0) * (255.0/219.0), y, fullRange);\n"
            "  float cb = lerp((u - 128.0/255.0) * (255.0/224.0), u - 128.0/255.0, fullRange);\n"
            "  float cr = lerp((v - 128.0/255.0) * (255.0/224.0), v - 128.0/255.0, fullRange);\n"
            "  float3 rgb709 = float3(yy + 1.5748 * cr, yy - 0.187324 * cb - 0.468124 * cr, yy + 1.8556 * cb);\n"
            "  float3 rgb601 = float3(yy + 1.402 * cr, yy - 0.344136 * cb - 0.714136 * cr, yy + 1.772 * cb);\n"
            "  return float4(saturate(lerp(rgb601, rgb709, bt709)), 1.0);\n"
            "}\n"
            "float4 PSPlanar(VSOut i) : SV_Target {\n"
            "  return yuvToRgba(texY.Sample(smp, i.uv), texU.Sample(smp, i.uv), texV.Sample(smp, i.uv));\n"
            "}\n"
            "float4 PSNv12(VSOut i) : SV_Target {\n"
            "  float2 uv = texUV.Sample(smp, i.uv);\n"
            "  return yuvToRgba(texY.Sample(smp, i.uv), uv.x, uv.y);\n"
            "}\n";
        ComPtr<ID3DBlob> vsB,psPlanarB,psNv12B,err;
        DX(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"VSMain","vs_5_0",0,0,&vsB,&err));
        DX(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"PSPlanar","ps_5_0",0,0,&psPlanarB,&err));
        DX(D3DCompile(hlsl,strlen(hlsl),nullptr,nullptr,nullptr,"PSNv12","ps_5_0",0,0,&psNv12B,&err));
        DX(dev->CreateVertexShader(vsB->GetBufferPointer(),vsB->GetBufferSize(),nullptr,&vs));
        DX(dev->CreatePixelShader(psPlanarB->GetBufferPointer(),psPlanarB->GetBufferSize(),nullptr,&psPlanar));
        DX(dev->CreatePixelShader(psNv12B->GetBufferPointer(),psNv12B->GetBufferSize(),nullptr,&psNv12));
        D3D11_SAMPLER_DESC sd{};
        sd.Filter=D3D11_FILTER_MIN_MAG_MIP_LINEAR;
        sd.AddressU=sd.AddressV=sd.AddressW=D3D11_TEXTURE_ADDRESS_CLAMP;
        sd.MaxLOD=D3D11_FLOAT32_MAX;
        DX(dev->CreateSamplerState(&sd,&sampler));
        D3D11_BUFFER_DESC bd{};
        bd.ByteWidth=sizeof(Params);
        bd.Usage=D3D11_USAGE_DYNAMIC;
        bd.BindFlags=D3D11_BIND_CONSTANT_BUFFER;
        bd.CPUAccessFlags=D3D11_CPU_ACCESS_WRITE;
        DX(dev->CreateBuffer(&bd,nullptr,&cbuf));
        shadersReady=true;
    }

    static void makePlane(ID3D11Device* dev,unsigned w,unsigned h,DXGI_FORMAT fmt,
                          ComPtr<ID3D11Texture2D>& tex,ComPtr<ID3D11ShaderResourceView>& srv){
        D3D11_TEXTURE2D_DESC td{};
        td.Width=w;td.Height=h;td.MipLevels=1;td.ArraySize=1;
        td.Format=fmt;td.SampleDesc.Count=1;
        td.Usage=D3D11_USAGE_DYNAMIC;
        td.BindFlags=D3D11_BIND_SHADER_RESOURCE;
        td.CPUAccessFlags=D3D11_CPU_ACCESS_WRITE;
        DX(dev->CreateTexture2D(&td,nullptr,&tex));
        DX(dev->CreateShaderResourceView(tex.Get(),nullptr,&srv));
    }

    void ensureTextures(ID3D11Device* dev,unsigned w,unsigned h,int fmt){
        const bool is444=(fmt==AV_PIX_FMT_YUV444P||fmt==AV_PIX_FMT_YUVJ444P);
        const bool isNv12=(fmt==AV_PIX_FMT_NV12);
        const int normFmt=is444?AV_PIX_FMT_YUV444P:(isNv12?AV_PIX_FMT_NV12:AV_PIX_FMT_YUV420P);
        if(texW==w&&texH==h&&texFmt==normFmt&&texY&&srvY)return;
        srvY.Reset();srvU.Reset();srvV.Reset();
        texY.Reset();texU.Reset();texV.Reset();
        makePlane(dev,w,h,DXGI_FORMAT_R8_UNORM,texY,srvY);
        if(is444){
            makePlane(dev,w,h,DXGI_FORMAT_R8_UNORM,texU,srvU);
            makePlane(dev,w,h,DXGI_FORMAT_R8_UNORM,texV,srvV);
        }else if(isNv12){
            makePlane(dev,(w+1)/2,(h+1)/2,DXGI_FORMAT_R8G8_UNORM,texU,srvU);
        }else{
            makePlane(dev,(w+1)/2,(h+1)/2,DXGI_FORMAT_R8_UNORM,texU,srvU);
            makePlane(dev,(w+1)/2,(h+1)/2,DXGI_FORMAT_R8_UNORM,texV,srvV);
        }
        texW=w;texH=h;texFmt=normFmt;
    }

    static void uploadPlane(ID3D11DeviceContext* ctx,ID3D11Texture2D* tex,
                            const uint8_t* src,int stride,unsigned rowBytes,unsigned rows){
        D3D11_MAPPED_SUBRESOURCE map{};
        DX(ctx->Map(tex,0,D3D11_MAP_WRITE_DISCARD,0,&map));
        auto* dst=static_cast<uint8_t*>(map.pData);
        if(stride>=0&&unsigned(stride)==map.RowPitch&&rowBytes==map.RowPitch){
            memcpy(dst,src,size_t(rows)*rowBytes);
        }else{
            for(unsigned y=0;y<rows;++y){
                memcpy(dst+size_t(y)*map.RowPitch,src+intptr_t(y)*stride,rowBytes);
            }
        }
        ctx->Unmap(tex,0);
    }

    void render(ID3D11Device* dev,ID3D11DeviceContext* ctx,IDXGISwapChain2* swap,
                AVFrame* f,const RECT& dstRect){
        ensureShaders(dev);
        ensureTextures(dev,unsigned(f->width),unsigned(f->height),f->format);
        if(!rtv){
            ComPtr<ID3D11Texture2D> target;
            DX(swap->GetBuffer(0,IID_PPV_ARGS(&target)));
            DX(dev->CreateRenderTargetView(target.Get(),nullptr,&rtv));
        }
        const unsigned w=unsigned(f->width),h=unsigned(f->height);
        uploadPlane(ctx,texY.Get(),f->data[0],f->linesize[0],w,h);
        if(texFmt==AV_PIX_FMT_YUV444P){
            uploadPlane(ctx,texU.Get(),f->data[1],f->linesize[1],w,h);
            uploadPlane(ctx,texV.Get(),f->data[2],f->linesize[2],w,h);
        }else if(texFmt==AV_PIX_FMT_NV12){
            uploadPlane(ctx,texU.Get(),f->data[1],f->linesize[1],((w+1)/2)*2,(h+1)/2);
        }else{
            uploadPlane(ctx,texU.Get(),f->data[1],f->linesize[1],(w+1)/2,(h+1)/2);
            uploadPlane(ctx,texV.Get(),f->data[2],f->linesize[2],(w+1)/2,(h+1)/2);
        }
        const bool full=(f->color_range==AVCOL_RANGE_JPEG||f->format==AV_PIX_FMT_YUVJ444P||f->format==AV_PIX_FMT_YUVJ420P);
        const bool bt709=(f->colorspace==AVCOL_SPC_BT709||(f->colorspace==AVCOL_SPC_UNSPECIFIED&&h>=720));
        D3D11_MAPPED_SUBRESOURCE cmap{};
        DX(ctx->Map(cbuf.Get(),0,D3D11_MAP_WRITE_DISCARD,0,&cmap));
        Params p{full?1.f:0.f,bt709?1.f:0.f,0.f,0.f};
        memcpy(cmap.pData,&p,sizeof(p));
        ctx->Unmap(cbuf.Get(),0);

        const float black[4]={0.f,0.f,0.f,1.f};
        ID3D11RenderTargetView* outRtv=rtv.Get();
        ctx->ClearRenderTargetView(outRtv,black);
        ctx->OMSetBlendState(nullptr,nullptr,0xffffffff);
        ctx->OMSetRenderTargets(1,&outRtv,nullptr);
        ctx->IASetInputLayout(nullptr);
        ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        D3D11_VIEWPORT vp{};
        vp.TopLeftX=float(dstRect.left);
        vp.TopLeftY=float(dstRect.top);
        vp.Width=float(std::max<LONG>(1,dstRect.right-dstRect.left));
        vp.Height=float(std::max<LONG>(1,dstRect.bottom-dstRect.top));
        vp.MinDepth=0.f;vp.MaxDepth=1.f;
        ctx->RSSetViewports(1,&vp);
        ctx->VSSetShader(vs.Get(),nullptr,0);
        ctx->PSSetShader(texFmt==AV_PIX_FMT_NV12?psNv12.Get():psPlanar.Get(),nullptr,0);
        ID3D11Buffer* cbs[1]={cbuf.Get()};
        ctx->PSSetConstantBuffers(0,1,cbs);
        ID3D11SamplerState* smps[1]={sampler.Get()};
        ctx->PSSetSamplers(0,1,smps);
        ID3D11ShaderResourceView* srvs[3]={srvY.Get(),srvU.Get(),srvV.Get()};
        ctx->PSSetShaderResources(0,3,srvs);
        ctx->Draw(3,0);
        ID3D11ShaderResourceView* nullSrvs[3]={nullptr,nullptr,nullptr};
        ctx->PSSetShaderResources(0,3,nullSrvs);
        ID3D11RenderTargetView* nullRtv=nullptr;
        ctx->OMSetRenderTargets(1,&nullRtv,nullptr);
    }
};

struct Output{
    bool tearing=false;
    bool fullscreen=false;
    HWND hwnd=nullptr;
    HANDLE wait=nullptr;
    unsigned width=0,height=0;
    unsigned clientW=0,clientH=0;
    int codecId=0;
    UINT swapFlags=DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
    WINDOWPLACEMENT savedPlacement{sizeof(WINDOWPLACEMENT)};
    DWORD savedStyle=WS_OVERLAPPEDWINDOW;
    RECT dstRect{0,0,0,0};
    ComPtr<IDXGISwapChain2> swap;
    ComPtr<ID3D11VideoProcessorEnumerator> enumerator;
    ComPtr<ID3D11VideoProcessor> processor;
    ComPtr<ID3D11VideoProcessorOutputView> view;
    ComPtr<ID3D11Texture2D> swTexture;
    unsigned swTexW=0,swTexH=0;
    std::vector<uint8_t> swBgra;
    SwYuvRenderer swYuv;
    AVD3D11VADeviceContext *gpu=nullptr;
    int lastYuvMatrix=-1;
    int lastNominalRange=-1;
    int lastInputRgb=-1;
    static RECT computeVideoRect(unsigned viewW,unsigned viewH,unsigned vidW,unsigned vidH){
        if(!viewW||!viewH||!vidW||!vidH)return RECT{0,0,LONG(viewW),LONG(viewH)};
        double scale=std::min(double(viewW)/double(vidW),double(viewH)/double(vidH));
        LONG rw=std::max<LONG>(1,LONG(std::llround(double(vidW)*scale)));
        LONG rh=std::max<LONG>(1,LONG(std::llround(double(vidH)*scale)));
        LONG ox=(LONG(viewW)-rw)/2;
        LONG oy=(LONG(viewH)-rh)/2;
        return RECT{ox,oy,ox+rw,oy+rh};
    }
    void rebuildProcessorAndView(unsigned outW,unsigned outH){
        view.Reset();processor.Reset();enumerator.Reset();
        dstRect=computeVideoRect(outW,outH,width,height);
        clientW=outW;clientH=outH;
        D3D11_VIDEO_PROCESSOR_CONTENT_DESC content{};
        content.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
        content.InputWidth=width;content.InputHeight=height;
        content.OutputWidth=outW;content.OutputHeight=outH;
        content.InputFrameRate=content.OutputFrameRate={60,1};
        content.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
        DX(gpu->video_device->CreateVideoProcessorEnumerator(&content,&enumerator));
        DX(gpu->video_device->CreateVideoProcessor(enumerator.Get(),0,&processor));
        ComPtr<ID3D11Texture2D> target;
        DX(swap->GetBuffer(0,IID_PPV_ARGS(&target)));
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC ov{};ov.ViewDimension=D3D11_VPOV_DIMENSION_TEXTURE2D;
        DX(gpu->video_device->CreateVideoProcessorOutputView(target.Get(),enumerator.Get(),&ov,&view));
        RECT srcArea{0,0,LONG(width),LONG(height)};
        RECT tgtArea{0,0,LONG(outW),LONG(outH)};
        D3D11_VIDEO_COLOR bg{};bg.RGBA={0.f,0.f,0.f,1.f};
        gpu->video_context->VideoProcessorSetOutputBackgroundColor(processor.Get(),FALSE,&bg);
        gpu->video_context->VideoProcessorSetOutputTargetRect(processor.Get(),TRUE,&tgtArea);
        gpu->video_context->VideoProcessorSetStreamSourceRect(processor.Get(),0,TRUE,&srcArea);
        gpu->video_context->VideoProcessorSetStreamDestRect(processor.Get(),0,TRUE,&dstRect);
        gpu->video_context->VideoProcessorSetStreamAutoProcessingMode(processor.Get(),0,FALSE);
        lastYuvMatrix=-1;lastNominalRange=-1;lastInputRgb=-1;
        controls.setVideoArea(hwnd,dstRect);
        controls.syncMouseCapture(hwnd);
        controls.layoutToast(hwnd);
    }
    void resizeToClient(){
        if(!hwnd||!swap||!gpu)return;
        RECT rc{};GetClientRect(hwnd,&rc);
        unsigned nw=rc.right>0?unsigned(rc.right):0;
        unsigned nh=rc.bottom>0?unsigned(rc.bottom):0;
        if(nw<2||nh<2)return;
        if(nw!=clientW||nh!=clientH){
            DeviceLock guard(gpu);
            view.Reset();
            swYuv.releaseTarget();
            DX(swap->ResizeBuffers(2,nw,nh,DXGI_FORMAT_B8G8R8A8_UNORM,swapFlags));
            rebuildProcessorAndView(nw,nh);
        }else{
            controls.setVideoArea(hwnd,dstRect);
            controls.syncMouseCapture(hwnd);
            controls.layoutToast(hwnd);
        }
    }
    void setFullscreen(bool on){
        if(!hwnd||on==fullscreen)return;
        if(on){
            savedStyle=DWORD(GetWindowLongPtrW(hwnd,GWL_STYLE));
            GetWindowPlacement(hwnd,&savedPlacement);
            MONITORINFO mi{sizeof(mi)};
            GetMonitorInfoW(MonitorFromWindow(hwnd,MONITOR_DEFAULTTONEAREST),&mi);
            SetWindowLongPtrW(hwnd,GWL_STYLE,(savedStyle&~WS_OVERLAPPEDWINDOW)|WS_POPUP|WS_VISIBLE);
            SetWindowPos(hwnd,HWND_TOP,mi.rcMonitor.left,mi.rcMonitor.top,
                mi.rcMonitor.right-mi.rcMonitor.left,mi.rcMonitor.bottom-mi.rcMonitor.top,
                SWP_NOOWNERZORDER|SWP_FRAMECHANGED);
            fullscreen=true;
        }else{
            SetWindowLongPtrW(hwnd,GWL_STYLE,savedStyle|WS_VISIBLE);
            SetWindowPlacement(hwnd,&savedPlacement);
            SetWindowPos(hwnd,nullptr,0,0,0,0,
                SWP_NOMOVE|SWP_NOSIZE|SWP_NOZORDER|SWP_NOOWNERZORDER|SWP_FRAMECHANGED);
            fullscreen=false;
        }
        controls.setFullscreen(hwnd,fullscreen);
        resizeToClient();
    }
    void presentBlank(){
        if(!swap||!gpu)return;
        {
            DeviceLock guard(gpu);
            ComPtr<ID3D11Texture2D> back;
            if(SUCCEEDED(swap->GetBuffer(0,IID_PPV_ARGS(&back)))){
                ComPtr<ID3D11RenderTargetView> rtv;
                if(SUCCEEDED(gpu->device->CreateRenderTargetView(back.Get(),nullptr,&rtv))){
                    const float clearColor[4]={0.04f,0.06f,0.09f,1.0f};
                    gpu->device_context->ClearRenderTargetView(rtv.Get(),clearColor);
                }
            }
        }
        swap->Present(1,0);
    }
    void init(AVBufferRef *device,AVFrame* frame,int codecId){
        width=frame&&frame->width>0?unsigned(frame->width):1280u;
        height=frame&&frame->height>0?unsigned(frame->height):720u;
        this->codecId=codecId;
        gpu=(AVD3D11VADeviceContext*)((AVHWDeviceContext*)device->data)->hwctx;
        if(!gpu->video_device||!gpu->video_context)throw std::runtime_error("no video device");
        WNDCLASSW wc{};wc.lpfnWndProc=windowProc;wc.hInstance=GetModuleHandleW(nullptr);
        wc.hIcon=LoadIconW(wc.hInstance,MAKEINTRESOURCEW(1));
        wc.lpszClassName=L"StreamD3D11";wc.hCursor=LoadCursor(nullptr,IDC_ARROW);
        RegisterClassW(&wc);
        MONITORINFO workInfo{sizeof(workInfo)};
        GetMonitorInfoW(MonitorFromPoint(POINT{0,0},MONITOR_DEFAULTTOPRIMARY),&workInfo);
        LONG maxW=std::max<LONG>(640,(workInfo.rcWork.right-workInfo.rcWork.left)-40);
        LONG maxH=std::max<LONG>(360,(workInfo.rcWork.bottom-workInfo.rcWork.top)-80);
        double fit=std::min({1.0,double(maxW)/double(width),double(maxH)/double(height)});
        LONG winClientW=std::max<LONG>(320,LONG(std::llround(double(width)*fit)));
        LONG winClientH=std::max<LONG>(180,LONG(std::llround(double(height)*fit)));
        DWORD style=WS_OVERLAPPEDWINDOW;
        RECT rect{0,0,winClientW,winClientH};
        AdjustWindowRect(&rect,style,FALSE);
        hwnd=CreateWindowW(wc.lpszClassName,L"Stream  •  D3D11",style,CW_USEDEFAULT,CW_USEDEFAULT,rect.right-rect.left,rect.bottom-rect.top,nullptr,nullptr,wc.hInstance,nullptr);
        if(!hwnd)throw std::runtime_error("window");
        savedStyle=style;
        GetWindowPlacement(hwnd,&savedPlacement);
        bool wantFs=(getenv("STREAM_FULLSCREEN")&&!strcmp(getenv("STREAM_FULLSCREEN"),"1"))||
                    (frame&&width==unsigned(GetSystemMetrics(SM_CXSCREEN))&&height==unsigned(GetSystemMetrics(SM_CYSCREEN)));
        if(wantFs){
            MONITORINFO mi{sizeof(mi)};
            GetMonitorInfoW(MonitorFromWindow(hwnd,MONITOR_DEFAULTTONEAREST),&mi);
            SetWindowLongPtrW(hwnd,GWL_STYLE,WS_POPUP);
            SetWindowPos(hwnd,HWND_TOP,mi.rcMonitor.left,mi.rcMonitor.top,
                mi.rcMonitor.right-mi.rcMonitor.left,mi.rcMonitor.bottom-mi.rcMonitor.top,
                SWP_NOOWNERZORDER|SWP_FRAMECHANGED);
            fullscreen=true;
        }
        RECT initClient{};GetClientRect(hwnd,&initClient);
        unsigned initW=initClient.right>1?unsigned(initClient.right):width;
        unsigned initH=initClient.bottom>1?unsigned(initClient.bottom):height;
        ComPtr<IDXGIDevice> dx;ComPtr<IDXGIAdapter> adapter;ComPtr<IDXGIFactory2> factory;
        DX(gpu->device->QueryInterface(IID_PPV_ARGS(&dx)));
        dx->SetGPUThreadPriority(7);
        DX(dx->GetAdapter(&adapter));DX(adapter->GetParent(IID_PPV_ARGS(&factory)));
        swapFlags=DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
        if(!getenv("STREAM_TEARING") || strcmp(getenv("STREAM_TEARING"),"0")!=0){
            ComPtr<IDXGIFactory5> f5;
            BOOL allow=FALSE;
            if(SUCCEEDED(factory.As(&f5)) && SUCCEEDED(f5->CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING,&allow,sizeof allow)) && allow){
                swapFlags|=DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING;
                tearing=true;
                fprintf(stderr,"tearing=1\n");
            }
        }
        DXGI_SWAP_CHAIN_DESC1 desc{};
        desc.Width=initW;desc.Height=initH;desc.Format=DXGI_FORMAT_B8G8R8A8_UNORM;desc.SampleDesc.Count=1;
        desc.BufferUsage=DXGI_USAGE_RENDER_TARGET_OUTPUT;desc.BufferCount=2;desc.SwapEffect=DXGI_SWAP_EFFECT_FLIP_DISCARD;
        desc.Flags=swapFlags;
        ComPtr<IDXGISwapChain1> first;
        DX(factory->CreateSwapChainForHwnd(gpu->device,hwnd,&desc,nullptr,nullptr,&first));
        DX(first.As(&swap));DX(swap->SetMaximumFrameLatency(1));wait=swap->GetFrameLatencyWaitableObject();
        factory->MakeWindowAssociation(hwnd,DXGI_MWA_NO_ALT_ENTER);
        {
            DeviceLock guard(gpu);
            rebuildProcessorAndView(initW,initH);
        }
        gOutput=this;
        onFullscreenToggle=[](HWND){if(gOutput)gOutput->setFullscreen(!gOutput->fullscreen);};
        const bool metricsBenchmark=getenv("STREAM_METRICS")&&atoi(getenv("STREAM_METRICS"))==1;
        metrics.setVideo(codecId,width,height);
        metrics.init(hwnd,adapter.Get());
        controls.setFullscreen(hwnd,fullscreen);
        controls.init(hwnd);
        cursorInbox.attach(hwnd);
        ShowWindow(hwnd,metricsBenchmark?SW_SHOWNOACTIVATE:SW_SHOW);
        if(!metricsBenchmark){
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }
        controls.syncMouseCapture(hwnd);
        RECT client{};GetClientRect(hwnd,&client);
        DEVMODEW display{};display.dmSize=sizeof(display);
        if(EnumDisplaySettingsW(nullptr,ENUM_CURRENT_SETTINGS,&display))
            fprintf(stderr,"display=%lux%lu refresh_hz=%lu\n",display.dmPelsWidth,display.dmPelsHeight,display.dmDisplayFrequency);
        if(frame&&frame->format==AV_PIX_FMT_D3D11&&frame->data[0]){
            D3D11_TEXTURE2D_DESC td{};((ID3D11Texture2D*)frame->data[0])->GetDesc(&td);
            fprintf(stderr,"surface=d3d11va texture=%u video=%ux%u client=%ldx%ld fullscreen=%d flip=discard queue=1\n",
                td.Format,width,height,client.right,client.bottom,int(fullscreen));
        }else if(frame&&isSwYuvFormat(frame->format)){
            fprintf(stderr,"surface=sw_%s video=%ux%u client=%ldx%ld fullscreen=%d flip=discard queue=1\n",swYuvName(frame->format),width,height,client.right,client.bottom,int(fullscreen));
        }else{
            const char* fmtName=frame?av_get_pix_fmt_name(static_cast<AVPixelFormat>(frame->format)):"pending";
            fprintf(stderr,"surface=software pix_fmt=%s video=%ux%u client=%ldx%ld fullscreen=%d flip=discard queue=1\n",
                fmtName?fmtName:"unknown",width,height,client.right,client.bottom,int(fullscreen));
        }
    }
    void show(AVFrame* f,bool vsync){
        auto start=Clock::now();
        if(width!=unsigned(f->width)||height!=unsigned(f->height)){
            width=unsigned(f->width);height=unsigned(f->height);
            DeviceLock guard(gpu);
            rebuildProcessorAndView(clientW,clientH);
            metrics.setVideo(codecId,width,height);
        }
        if(f->color_trc==AVCOL_TRC_SMPTE2084||f->color_trc==AVCOL_TRC_ARIB_STD_B67)throw std::runtime_error("HDR requires tone mapping");
        if(f->format==AV_PIX_FMT_D3D11){
            DeviceLock guard(gpu);
            D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC iv{};iv.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
            iv.Texture2D.ArraySlice=(UINT)(uintptr_t)f->data[1];
            ComPtr<ID3D11VideoProcessorInputView> input;
            DX(gpu->video_device->CreateVideoProcessorInputView((ID3D11Texture2D*)f->data[0],enumerator.Get(),&iv,&input));
            int yuvMatrix=(f->colorspace==AVCOL_SPC_BT709||(f->colorspace==AVCOL_SPC_UNSPECIFIED&&height>=720))?1:0;
            int nominalRange=(f->color_range==AVCOL_RANGE_JPEG)?2:1;
            if(lastInputRgb!=0||yuvMatrix!=lastYuvMatrix||nominalRange!=lastNominalRange){
                D3D11_VIDEO_PROCESSOR_COLOR_SPACE color{};
                color.YCbCr_Matrix=yuvMatrix;
                color.Nominal_Range=nominalRange;
                gpu->video_context->VideoProcessorSetStreamColorSpace(processor.Get(),0,&color);
                lastYuvMatrix=yuvMatrix;
                lastNominalRange=nominalRange;
                lastInputRgb=0;
            }
            D3D11_VIDEO_PROCESSOR_STREAM stream{};stream.Enable=TRUE;stream.pInputSurface=input.Get();
            DX(gpu->video_context->VideoProcessorBlt(processor.Get(),view.Get(),0,1,&stream));
#ifdef STREAM_DXGI_LAB
            m2::lab.sample(hwnd,gpu,swap.Get(),width,height,f->pts);
#endif
        }else if(isSwYuvFormat(f->format)){
            DeviceLock guard(gpu);
            swYuv.render(gpu->device,gpu->device_context,swap.Get(),f,dstRect);
#ifdef STREAM_DXGI_LAB
            m2::lab.sample(hwnd,gpu,swap.Get(),width,height,f->pts);
#endif
        }else{
            if(!convertFrameToBgra(f,swBgra))throw std::runtime_error("unsupported software frame format");
            DeviceLock guard(gpu);
            if(!swTexture||swTexW!=width||swTexH!=height){
                swTexture.Reset();
                D3D11_TEXTURE2D_DESC td{};
                td.Width=width;td.Height=height;td.MipLevels=1;td.ArraySize=1;
                td.Format=DXGI_FORMAT_B8G8R8A8_UNORM;td.SampleDesc.Count=1;
                td.Usage=D3D11_USAGE_DEFAULT;td.BindFlags=0;
                DX(gpu->device->CreateTexture2D(&td,nullptr,&swTexture));
                swTexW=width;swTexH=height;
            }
            gpu->device_context->UpdateSubresource(swTexture.Get(),0,nullptr,swBgra.data(),width*4,0);
            D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC iv{};iv.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
            ComPtr<ID3D11VideoProcessorInputView> input;
            if(SUCCEEDED(gpu->video_device->CreateVideoProcessorInputView(swTexture.Get(),enumerator.Get(),&iv,&input))){
                if(lastInputRgb!=1){
                    D3D11_VIDEO_PROCESSOR_COLOR_SPACE color{};
                    color.RGB_Range=0;
                    gpu->video_context->VideoProcessorSetStreamColorSpace(processor.Get(),0,&color);
                    lastInputRgb=1;
                }
                D3D11_VIDEO_PROCESSOR_STREAM stream{};stream.Enable=TRUE;stream.pInputSurface=input.Get();
                DX(gpu->video_context->VideoProcessorBlt(processor.Get(),view.Get(),0,1,&stream));
            }else{
                ComPtr<ID3D11Texture2D> target;
                DX(swap->GetBuffer(0,IID_PPV_ARGS(&target)));
                UINT copyW=std::min(width,clientW);
                UINT copyH=std::min(height,clientH);
                D3D11_BOX srcBox{0,0,0,copyW,copyH,1};
                UINT dstX=(clientW>copyW)?(clientW-copyW)/2:0;
                UINT dstY=(clientH>copyH)?(clientH-copyH)/2:0;
                gpu->device_context->CopySubresourceRegion(target.Get(),0,dstX,dstY,0,swTexture.Get(),0,&srcBox);
            }
        }
        if(metrics.enabled)metrics.blit.add(start);
        auto before=Clock::now();
        auto status=swap->Present(vsync?1:0,(!vsync&&tearing)?DXGI_PRESENT_ALLOW_TEARING:0);
        if(metrics.enabled){
            metrics.present.add(before);
            if(status==DXGI_STATUS_OCCLUDED)++metrics.occluded;
        }
        check(status,"DXGI Present");
    }
    ~Output(){
        if(gOutput==this){gOutput=nullptr;onFullscreenToggle=nullptr;}
        if(wait)CloseHandle(wait);if(hwnd)DestroyWindow(hwnd);
    }
};
static void resizeActiveOutput(){if(gOutput)gOutput->resizeToClient();}
extern "C" __declspec(dllexport) int stream_play(){
    _setmode(_fileno(stdin),_O_BINARY);
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    SetPriorityClass(GetCurrentProcess(),HIGH_PRIORITY_CLASS);
    struct TimerPeriod {
        bool ok;
        TimerPeriod(){ ok = timeBeginPeriod(1) == TIMERR_NOERROR; }
        ~TimerPeriod(){ if(ok) timeEndPeriod(1); }
    } timer_period;
    const bool framePacing=getenv("STREAM_FRAME_PACING")&&atoi(getenv("STREAM_FRAME_PACING"))==1;
    const bool vsync=framePacing||(getenv("STREAM_VSYNC")&&atoi(getenv("STREAM_VSYNC"))==1);
    int delay=getenv("STREAM_DELAY_MS")?std::clamp(atoi(getenv("STREAM_DELAY_MS")),0,200):0;
    Input input;Mailbox box;Output output;
    std::thread worker(decode,std::ref(input),std::ref(box));
    const bool waitForSlot=!getenv("STREAM_DXGI_WAIT")||atoi(getenv("STREAM_DXGI_WAIT"))!=0;
    bool ownsSlot=false;
    unsigned shown=0;
    const auto playStart=Clock::now();
    bool warnedNoFrames=false;
    bool diagToastActive=false;
    bool shownDecodeErrToast=false;
    bool announceImage=true;
    std::vector<double> durations;
    Clock::time_point lastKeyframeAsk{};
    try{
        for(;;){
            MSG msg{};
            while(PeekMessageW(&msg,nullptr,0,0,PM_REMOVE)){
                if(msg.message==WM_QUIT){
                    controls.releaseMouse(output.hwnd);
                    controls.shutdownHook();
                    ExitProcess(0);
                }
                TranslateMessage(&msg);DispatchMessageW(&msg);
            }
            controls.drainHookKeys();
            controls.tick(output.hwnd);
            controls.send(output.hwnd);
            if(box.wantKeyframe.load(std::memory_order_acquire)&&
               Clock::now()-lastKeyframeAsk>=std::chrono::milliseconds(250)){
                lastKeyframeAsk=Clock::now();
                box.wantKeyframe.store(false,std::memory_order_release);
                controls.requestKeyframe();
            }
            if(shown==0&&!warnedNoFrames&&!box.done&&Clock::now()-playStart>=std::chrono::seconds(4)){
                warnedNoFrames=true;
                fprintf(stderr,"player_no_video_frames=1\n");
                fflush(stderr);
                if(!output.hwnd&&input.deviceReady.load(std::memory_order_acquire)&&input.device){
                    output.init(input.device,nullptr,input.codecId.load(std::memory_order_relaxed));
                    output.presentBlank();
                }
                if(output.hwnd){
                    const bool hasErr=box.decodeErrors.load(std::memory_order_relaxed)>0;
                    controls.showToast(output.hwnd,
                        hasErr?L"Erro ao decodificar vídeo — verifique codec/4:4:4":L"Aguardando vídeo do host…",
                        true);
                    diagToastActive=true;
                    if(hasErr)shownDecodeErrToast=true;
                }
            }
            if(output.hwnd&&!shownDecodeErrToast&&box.consecutiveErrors.load(std::memory_order_relaxed)>=6){
                shownDecodeErrToast=true;
                diagToastActive=true;
                controls.showToast(output.hwnd,L"Erro ao decodificar vídeo — verifique codec/4:4:4",true);
            }
            if(output.hwnd&&input.linkLost.exchange(false,std::memory_order_acq_rel)){
                // The next frame hides it, as it does with the other notices.
                diagToastActive=true;
                announceImage=true;
                controls.showToast(output.hwnd,L"A rede caiu. Reconectando…",true);
            }
            if(output.hwnd&&input.captureLost.exchange(false,std::memory_order_acq_rel)){
                diagToastActive=true;
                controls.showToast(output.hwnd,L"A captura do PC foi interrompida. O Windows pode estar bloqueado ou pedindo autorização.",true);
            }
            if(output.hwnd){
                metrics.setMouse(controls.enabled,controls.relativeMode,controls.autoMouse.on);
                const wchar_t* text=quickNotice(input.notice.exchange(0,std::memory_order_acq_rel));
                if(text)controls.showToast(output.hwnd,text,false);
            }
            if(output.wait&&waitForSlot&&!ownsSlot){
                auto start=Clock::now();
                const DWORD limit=controls.waitLimit(50,Clock::now());
                DWORD rc=MsgWaitForMultipleObjects(1,&output.wait,FALSE,limit,QS_ALLINPUT);
                if(metrics.enabled)metrics.wait.add(start);
                if(rc==WAIT_OBJECT_0+1)continue;
                if(rc==WAIT_TIMEOUT&&limit<50)continue;
                if(rc==WAIT_TIMEOUT)++metrics.timeouts;
                if(rc==WAIT_FAILED)throw std::runtime_error("DXGI wait");
                if(rc==WAIT_TIMEOUT&&!box.done)continue;
                ownsSlot=true;
            }
            Clock::time_point t;bool last=box.done;
            AVFrame* f=box.tryTake(t);
            if(!f){
                if(last)break;
                if(box.frameEvent){
                    MsgWaitForMultipleObjects(1,&box.frameEvent,FALSE,controls.waitLimit(15,Clock::now()),QS_ALLINPUT);
                    continue;
                }
                f=box.take(t);
                if(!f){if(box.done)break;continue;}
            }
            if(metrics.enabled)metrics.queue.add(t);
            if(!output.hwnd)output.init(input.device,f,input.codecId.load(std::memory_order_relaxed));
            int curCodec=input.codecId.load(std::memory_order_relaxed);
            if(curCodec&&output.codecId!=curCodec){
                output.codecId=curCodec;
                metrics.setVideo(curCodec,output.width,output.height);
            }
#ifdef STREAM_DXGI_LAB
            if(!shown)m2::lab.start(input.raw);
#endif
            output.show(f,vsync);
            if(announceImage){
                announceImage=false;
                fprintf(stderr,"first_frame_rendered=1\n");
                fflush(stderr);
            }
            if(diagToastActive){
                diagToastActive=false;
                shownDecodeErrToast=false;
                if(!controls.pausedState.load(std::memory_order_acquire)){
                    controls.hideToast();
                }
            }
            if(input.trace)fprintf(stderr,"PRES %lld %.7f\n",(long long)f->pts,std::chrono::duration<double>(Clock::now().time_since_epoch()).count());
            ownsSlot=false;av_frame_free(&f);++shown;
            auto duration=std::chrono::duration<double,std::milli>(Clock::now()-t).count();
            if(durations.size()<60000)durations.push_back(duration);else durations[shown%60000]=duration;
            if(metrics.enabled)metrics.total.add(t);
            if(metrics.enabled||metrics.visible)metrics.tick(shown,box.drops.load(),duration);
            if(delay)Sleep(delay);
        }
    }catch(const std::exception& e){
        fprintf(stderr,"present: %s\n",e.what());
        fflush(stderr);
        controls.releaseMouse(output.hwnd);
        controls.shutdownHook();
        ExitProcess(2);
    }
    worker.join();
    controls.releaseMouse(output.hwnd);
    controls.shutdownHook();
    metrics.report();
    std::sort(durations.begin(),durations.end());
    auto pct=[&](double quantile){return durations.empty()?0.0:durations[size_t((durations.size()-1)*quantile)];};
    fprintf(stderr,"startup_drops=%u steady_drops=%u\n",box.firstSecondDrops,box.drops-box.firstSecondDrops);
    fprintf(stderr,"decoded=%u presented=%u superseded=%u ready_to_present_ms p50=%.3f p95=%.3f p99=%.3f\n",box.decoded,shown,box.drops.load(),pct(.5),pct(.95),pct(.99));
    return box.failed||!shown||box.decoded!=shown+box.drops?1:0;
}
