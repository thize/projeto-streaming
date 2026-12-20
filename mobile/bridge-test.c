// Exercise the public C interface, including cancellation from the UI thread.
// No device permissions, stored pairing or LAN discovery are involved.
#include "Stream.h"
#include <arpa/inet.h>
#include <assert.h>
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <sys/socket.h>
#include <unistd.h>

typedef struct {
    Session *session;
    atomic_int returned, callbacks;
    const char *address;
} Probe;

static int32_t callback(void *context, int32_t kind, const uint8_t *bytes, int32_t count) {
    Probe *probe = context;
    assert(!atomic_load(&probe->returned));
    assert(kind == 8 && bytes && count > 0);
    atomic_fetch_add(&probe->callbacks, 1);
    return 0;
}

static void *run(void *arg) {
    Probe *probe = arg;
    stream_run(probe->session, probe->address, "", probe, callback);
    atomic_store(&probe->returned, 1);
    return NULL;
}

int main(void) {
    int listener = socket(AF_INET, SOCK_DGRAM, 0);
    assert(listener >= 0);
    struct sockaddr_in local = {.sin_family = AF_INET, .sin_port = htons(4344),
                                .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    if (bind(listener, (struct sockaddr *)&local, sizeof(local)) != 0) {
        perror("Test needs the loopback discovery port 4344");
        return 1;
    }
    enum { cycles = 500 };
    static Probe probes[cycles];
    static uint8_t preview[160*90*4];
    const uint8_t text[] = "sample";
    const int16_t voice[240] = {0};
    for (int i = 0; i < cycles; ++i) {
        Probe *p = &probes[i];
        p->address = i % 2 ? "127.0.0.1" : "invalid";
        Session *s = p->session = stream_new();
        assert(s);
        pthread_t worker;
        assert(!pthread_create(&worker, NULL, run, p));
        if (i % 2) {
            struct pollfd poller = {listener, POLLIN, 0};
            assert(poll(&poller, 1, 3000) == 1);
            uint8_t data[256];
            assert(recv(listener, data, sizeof(data), 0) > 0);
            assert(!atomic_load(&p->returned));
            stream_input(s, 2, -3, 1, 16, 0);
            stream_input(s, 2, -3, 0, 0, 0);
            stream_voice(s, voice);
            assert(!stream_preview(s, preview, sizeof(preview)-1));
            assert(stream_preview(s, preview, sizeof(preview)));
            assert(!stream_text(s, NULL, 1));
            assert(!stream_text(s, text, sizeof(text)));
            assert(stream_text(s, text, sizeof(text)-1));
            assert(!stream_launch(s, 24));
            assert(stream_launch(s, 23));
            stream_stop(s);
            stream_stop(s);
        }
        assert(!pthread_join(worker, NULL));
        assert(atomic_load(&p->returned));
        stream_free(s);
        p->session = NULL;
    }
    close(listener);
    for (int i = 0; i < cycles; ++i)
        assert(atomic_load(&probes[i].callbacks) == (i % 2 == 0));
    puts("OK 500 C ABI sessions, 250 live cancellations, 250 errors, no late callbacks");
}
