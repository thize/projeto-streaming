// A single C process exercises the lifetime contract across successive QUIC clients.
// Only bridge-live-test.py provides input. Never print incoming credentials or frames.
#include "Stream.h"
#include <arpa/inet.h>
#include <assert.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

enum Mode { PRE, HANDSHAKE, ROLE, FRAME, BLOCKED, NORMAL, END };
static const char *names[]={"pre","handshake","role","frame","blocked","normal"};
typedef struct {
    enum Mode mode;
    Session *session;
    char address[64], token[4098];
    pthread_t thread;
    atomic_int returned, held, released;
    unsigned callbacks, session_events, frames, after_request;
    _Atomic double started_stop;
} Probe;

static double now(void) {
    struct timespec t;
    assert(clock_gettime(CLOCK_MONOTONIC,&t)==0);
    return t.tv_sec+t.tv_nsec/1e9;
}

static void cancel(Probe *p) {
    p->started_stop=now();
    stream_stop(p->session);
    stream_stop(p->session);
}

static int32_t event(void *context,int32_t kind,const uint8_t *data,int32_t size) {
    Probe *p=context;
    assert(p && !atomic_load(&p->returned));
    assert(pthread_equal(pthread_self(),p->thread));
    assert(data && size>=0 && kind!=8 && kind!=23);
    assert(kind!=1 && kind!=2 && kind!=3);
    ++p->callbacks;
    if (p->started_stop) ++p->after_request;
    if (kind==4) {
        assert(++p->session_events==1 && size>0);
        if (p->mode==ROLE) cancel(p);
    }
    if (kind==5) {
        assert(p->session_events==1 && size>=5);
        assert(data[0]==0 && data[1]==0 && (data[2]==1 || (data[2]==0 && data[3]==1)));
        ++p->frames;
        if (p->frames==1 && p->mode==FRAME) cancel(p);
        if (p->frames==1 && p->mode==BLOCKED) {
            uint8_t prefix[5];
            memcpy(prefix,data,sizeof(prefix));
            atomic_store(&p->held,1);
            while(!atomic_load(&p->released)) usleep(1000);
            assert(!memcmp(prefix,data,sizeof(prefix)));
        }
    }
    return 0; // H.264 only, no optional services or sensors
}

static void *run(void *arg) {
    Probe *p=arg;
    p->thread=pthread_self();
    stream_run(p->session,p->address,p->token,p,event);
    atomic_store(&p->returned,1);
    return NULL;
}

static void trial(Probe *p,enum Mode mode) {
    p->mode=mode;
    assert(fgets(p->address,sizeof(p->address),stdin));
    assert(fgets(p->token,sizeof(p->token),stdin));
    p->address[strcspn(p->address,"\n")]=0;
    p->token[strcspn(p->token,"\n")]=0;
    assert(strchr(p->token,'.') && strlen(p->token)<=4096);
    p->session=stream_new();
    assert(p->session);
    int sink=-1;
    if (mode==PRE) cancel(p);
    if (mode==HANDSHAKE) {
        sink=socket(AF_INET,SOCK_DGRAM,0);
        struct sockaddr_in a={.sin_family=AF_INET,.sin_addr.s_addr=htonl(INADDR_LOOPBACK)};
        socklen_t n=sizeof(a);
        assert(sink>=0 && bind(sink,(struct sockaddr *)&a,n)==0);
        assert(getsockname(sink,(struct sockaddr *)&a,&n)==0);
        assert(ntohs(a.sin_port)>4344);
        snprintf(p->address,sizeof(p->address),"127.0.0.1:%u",ntohs(a.sin_port));
    }
    pthread_t thread;
    assert(!pthread_create(&thread,NULL,run,p));
    if (mode==HANDSHAKE) {
        struct pollfd fd={sink,POLLIN,0};
        assert(poll(&fd,1,5000)==1 && (fd.revents&POLLIN));
        assert(!atomic_load(&p->returned));
        cancel(p);
    } else if (mode==BLOCKED) {
        while(!atomic_load(&p->held)) {
            assert(!atomic_load(&p->returned));
            usleep(1000);
        }
        stream_revoke_capture(p->session,3);
        cancel(p);
        usleep(25000);
        assert(!atomic_load(&p->returned));
        atomic_store(&p->released,1);
    }
    assert(!pthread_join(thread,NULL) && atomic_load(&p->returned));
    double elapsed=p->started_stop ? now()-p->started_stop : 0;
    assert(mode==NORMAL || (p->started_stop && elapsed<2));
    assert(mode<=HANDSHAKE ? !p->callbacks : p->session_events==1);
    if (mode>=FRAME) assert(p->frames>0);
    if (mode==NORMAL) assert(p->frames>=8);
    // The worker has returned. No caller is allowed to access the handle after free.
    stream_stop(p->session);
    stream_free(p->session);
    p->session=NULL;
    memset(p->token,0,sizeof(p->token));
    if (sink>=0) close(sink);
    printf("%s callbacks=%u frames=%u after_stop_before_return=%u stop_ms=%.2f\n",
           names[mode],p->callbacks,p->frames,p->after_request,1000*elapsed);
    fflush(stdout);
}

int main(void) {
    static Probe probes[END];
    alarm(70);
    for(int mode=PRE;mode<END;++mode) trial(&probes[mode],mode);
    // Keep all contexts allocated, so a late call has a live tombstone to check.
    usleep(500000);
    puts("OK C ABI 6 sessions; no callbacks after return or free");
}
