// Native Linux player of the stream client: video (and, in a container, sound) on stdin, input
// records on stdout. See desktop/src/player.rs.
#include <errno.h>
#include <libavformat/avformat.h>
#include <libswresample/swresample.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <sys/socket.h>
#include <unistd.h>

#include "player.h"

#define VIDEO_TIMEOUT_MS 5000
#define WAITING_TOAST_MS 4000

int self_test(void);
int self_test_dmabuf(const char *kind);

static atomic_bool quit_requested;
static atomic_int input_failed;
static atomic_uint_fast64_t stream_bytes, stream_packets;
static Uint32 wake_event;

static pthread_mutex_t inbox_lock = PTHREAD_MUTEX_INITIALIZER;
static struct message *inbox_first, **inbox_last = &inbox_first;

void wake_main(void) {
    if (!wake_event)
        return;
    SDL_Event e = {.type = wake_event};
    SDL_PushEvent(&e);
}

static void post(int kind, const void *data, size_t size) {
    struct message *m = malloc(sizeof(*m) + size);
    if (!m)
        return;
    m->kind = kind;
    m->size = size;
    m->next = NULL;
    if (size)
        memcpy(m->data, data, size);
    pthread_mutex_lock(&inbox_lock);
    *inbox_last = m;
    inbox_last = &m->next;
    pthread_mutex_unlock(&inbox_lock);
    wake_main();
}

struct message *take_messages(void) {
    pthread_mutex_lock(&inbox_lock);
    struct message *first = inbox_first;
    inbox_first = NULL;
    inbox_last = &inbox_first;
    pthread_mutex_unlock(&inbox_lock);
    return first;
}

// Waits for data, giving up when the player closes. Returns bytes read, 0 at the end, -1 on error.
static ssize_t read_some(int fd, void *data, size_t size) {
    while (!atomic_load(&quit_requested)) {
        struct pollfd p = {.fd = fd, .events = POLLIN};
        int ready = poll(&p, 1, 50);
        if (ready < 0 && errno != EINTR)
            return -1;
        if (ready <= 0)
            continue;
        ssize_t n = read(fd, data, size);
        if (n < 0 && (errno == EINTR || errno == EAGAIN))
            continue;
        return n;
    }
    return 0;
}

// 1 whole, 0 end before the first byte, -1 cut in the middle.
static int read_exact(int fd, void *data, size_t size) {
    size_t done = 0;
    while (done < size) {
        ssize_t n = read_some(fd, (uint8_t *)data + done, size - done);
        if (n <= 0)
            return !n && !done ? 0 : atomic_load(&quit_requested) ? 0 : -1;
        done += (size_t)n;
    }
    return 1;
}

// Reads the raw stream: codec byte, then sized frames and notices. 0 on a clean end.
int read_raw(int fd) {
    uint8_t id = 0, head[4];
    int rc = read_exact(fd, &id, 1);
    if (rc <= 0)
        return rc;
    if (id < CODEC_H264 || id > CODEC_AV1)
        return -1;
    decoder_configure(id, NULL);
    while ((rc = read_exact(fd, head, 4)) == 1) {
        uint32_t n = get_le32(head);
        if (n == SIZE_LINK_LOST || n == SIZE_CAPTURE_LOST) {
            uint8_t notice[9] = {n == SIZE_LINK_LOST ? NOTICE_LINK : NOTICE_CAPTURE};
            uint64_t at = SDL_GetTicksNS();
            memcpy(notice + 1, &at, 8);
            post('n', notice, sizeof(notice));
            continue;
        }
        if (n == SIZE_HOST_CURSOR) {
            if (read_exact(fd, head, 4) != 1 || (n = get_le32(head)) > MAX_CURSOR_SIZE)
                return -1;
            uint8_t *body = malloc(n ? n : 1);
            if (!body || (n && read_exact(fd, body, n) != 1)) {
                free(body);
                return -1;
            }
            post('c', body, n);
            free(body);
            continue;
        }
        if (!n || n > MAX_FRAME_SIZE)
            return -1;
        AVPacket *packet = av_packet_alloc();
        if (!packet || av_new_packet(packet, (int)n) < 0 || read_exact(fd, packet->data, n) != 1) {
            av_packet_free(&packet);
            return -1;
        }
        packet->pts = (int64_t)SDL_GetTicksNS();
        atomic_fetch_add(&stream_bytes, n);
        atomic_fetch_add(&stream_packets, 1);
        if (!decoder_push(packet))
            return 0;
    }
    return rc;
}

// Sound of a container stream.
struct sound {
    AVCodecContext *codec;
    SwrContext *resample;
    SDL_AudioStream *stream;
    AVFrame *frame;
    AVChannelLayout layout;
    int format, rate;
};

static void sound_close(struct sound *s) {
    SDL_DestroyAudioStream(s->stream);
    swr_free(&s->resample);
    av_channel_layout_uninit(&s->layout);
    av_frame_free(&s->frame);
    avcodec_free_context(&s->codec);
}

static bool sound_open(struct sound *s, const AVCodecParameters *p) {
    const AVCodec *codec = avcodec_find_decoder(p->codec_id);
    if (!codec || !(s->codec = avcodec_alloc_context3(codec)) ||
        avcodec_parameters_to_context(s->codec, p) < 0 || avcodec_open2(s->codec, codec, NULL) < 0)
        return false;
    SDL_AudioSpec spec = {.format = SDL_AUDIO_F32, .channels = 2, .freq = 48000};
    s->stream = SDL_OpenAudioDeviceStream(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec, NULL, NULL);
    s->frame = av_frame_alloc();
    return s->stream && s->frame && SDL_ResumeAudioStreamDevice(s->stream);
}

static void sound_packet(struct sound *s, const AVPacket *packet) {
    if (avcodec_send_packet(s->codec, packet) < 0)
        return;
    while (avcodec_receive_frame(s->codec, s->frame) >= 0) {
        AVFrame *f = s->frame;
        if (s->resample && (f->format != s->format || f->sample_rate != s->rate ||
                            av_channel_layout_compare(&s->layout, &f->ch_layout))) {
            swr_free(&s->resample);
            SDL_ClearAudioStream(s->stream);
        }
        if (!s->resample) {
            AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO;
            av_channel_layout_uninit(&s->layout);
            if (av_channel_layout_copy(&s->layout, &f->ch_layout) < 0 ||
                swr_alloc_set_opts2(&s->resample, &stereo, AV_SAMPLE_FMT_FLT, 48000, &f->ch_layout, f->format,
                                    f->sample_rate, 0, NULL) < 0 ||
                swr_init(s->resample) < 0) {
                swr_free(&s->resample);
                return;
            }
            s->format = f->format;
            s->rate = f->sample_rate;
        }
        float pcm[8192 * 2];
        uint8_t *out = (uint8_t *)pcm;
        int count = swr_convert(s->resample, &out, 8192, (const uint8_t **)f->extended_data, f->nb_samples);
        // More than a quarter second waiting is lag that would never go away.
        if (SDL_GetAudioStreamQueued(s->stream) > 48000 * 8 / 4)
            SDL_ClearAudioStream(s->stream);
        if (count > 0)
            SDL_PutAudioStreamData(s->stream, pcm, count * 8);
    }
}

static int container_read(void *opaque, uint8_t *data, int size) {
    (void)opaque;
    ssize_t n = read_some(STDIN_FILENO, data, (size_t)size);
    return n > 0 ? (int)n : n < 0 ? AVERROR(errno) : AVERROR_EOF;
}

static int read_container(bool mkv, bool listen) {
    AVFormatContext *input = avformat_alloc_context();
    uint8_t *buffer = av_malloc(32768);
    AVIOContext *io = buffer ? avio_alloc_context(buffer, 32768, 0, NULL, container_read, NULL, NULL) : NULL;
    AVPacket *packet = av_packet_alloc();
    struct sound sound = {0};
    int result = -1;
    if (!input || !io || !packet) {
        if (!io)
            av_free(buffer);
        goto done;
    }
    input->pb = io;
    input->probesize = 131072;
    input->max_analyze_duration = 250000;
    if (avformat_open_input(&input, NULL, av_find_input_format(mkv ? "matroska" : "mpegts"), NULL) < 0 ||
        avformat_find_stream_info(input, NULL) < 0)
        goto done;
    int video = av_find_best_stream(input, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
    int audio = av_find_best_stream(input, AVMEDIA_TYPE_AUDIO, -1, -1, NULL, 0);
    if (video < 0)
        goto done;
    AVCodecParameters *p = input->streams[video]->codecpar;
    int codec = p->codec_id == AV_CODEC_ID_H264   ? CODEC_H264
                : p->codec_id == AV_CODEC_ID_HEVC ? CODEC_HEVC
                : p->codec_id == AV_CODEC_ID_AV1  ? CODEC_AV1
                                                  : 0;
    if (!codec)
        goto done;
    decoder_configure(codec, p);
    if (audio >= 0 && listen && !sound_open(&sound, input->streams[audio]->codecpar)) {
        SAY("player_audio=unavailable\n");
        sound_close(&sound);
        memset(&sound, 0, sizeof(sound));
    }
    while (!atomic_load(&quit_requested) && av_read_frame(input, packet) >= 0) {
        if (packet->stream_index == video) {
            AVPacket *next = av_packet_clone(packet);
            if (next) {
                next->pts = (int64_t)SDL_GetTicksNS();
                next->dts = AV_NOPTS_VALUE;
                atomic_fetch_add(&stream_bytes, (uint64_t)next->size);
                atomic_fetch_add(&stream_packets, 1);
                decoder_push(next);
            }
        } else if (packet->stream_index == audio && sound.stream) {
            sound_packet(&sound, packet);
        }
        av_packet_unref(packet);
    }
    result = 0;
done:
    sound_close(&sound);
    av_packet_free(&packet);
    avformat_close_input(&input);
    if (io)
        av_freep(&io->buffer);
    avio_context_free(&io);
    return result;
}

struct source {
    bool raw, mkv, listen;
};

static void *read_input(void *argument) {
    const struct source *source = argument;
    int rc = source->raw ? read_raw(STDIN_FILENO) : read_container(source->mkv, source->listen);
    if (rc < 0) {
        SAY("player_input_error=1\n");
        atomic_store(&input_failed, 1);
    }
    decoder_end();
    wake_main();
    return NULL;
}

static int env_fd(const char *name) {
    const char *value = getenv(name);
    int fd = value ? atoi(value) : -1;
    return fd >= 3 ? fd : -1;
}

// The sockets inherited from the client: vibration, statistics and the other computer's pointer.
static void *read_sockets(void *unused) {
    (void)unused;
    struct pollfd fds[3] = {
        {.fd = env_fd("STREAM_RUMBLE_FD"), .events = POLLIN},
        {.fd = env_fd("STREAM_STATS_FD"), .events = POLLIN},
        {.fd = env_fd("STREAM_CURSOR_FD"), .events = POLLIN},
    };
    while (!atomic_load(&quit_requested)) {
        if (poll(fds, 3, 50) <= 0)
            continue;
        for (int i = 0; i < 2; i++) {
            if (!fds[i].revents)
                continue;
            uint8_t data[64];
            ssize_t n = recv(fds[i].fd, data, sizeof(data), MSG_DONTWAIT);
            if (n > 0)
                post(i ? 's' : 'r', data, (size_t)n);
            else if (!n || (errno != EAGAIN && errno != EINTR))
                fds[i].fd = -1; // a closed socket stays readable forever
        }
        if (fds[2].revents) {
            uint8_t head[4];
            uint32_t n = 0;
            uint8_t *body = NULL;
            bool ok = read_exact(fds[2].fd, head, 4) == 1 && (n = get_le32(head)) <= MAX_CURSOR_SIZE &&
                      (body = malloc(n ? n : 1)) && (!n || read_exact(fds[2].fd, body, n) == 1);
            if (ok)
                post('c', body, n);
            else
                fds[2].fd = -1;
            free(body);
        }
    }
    return NULL;
}

struct session {
    struct net_stats net;
    bool announce;      // the next picture is the first of a session
    uint64_t notice_at; // pictures older than this do not clear the notice
};

static void show_notice(struct session *s, enum notice notice, uint64_t at_ns) {
    overlay_notice(notice);
    s->notice_at = at_ns;
    // The next session in this window has its own first image.
    if (notice == NOTICE_LINK)
        s->announce = true;
}

static void handle_messages(struct session *s) {
    for (struct message *m = take_messages(), *next; m; m = next) {
        next = m->next;
        uint8_t rumble[3];
        if (m->kind == 'c') {
            render_cursor_message(m->data, m->size);
        } else if (m->kind == 'r' && parse_rumble(m->data, m->size, rumble)) {
            pads_rumble(rumble[0], rumble[1], rumble[2]);
        } else if (m->kind == 's' && m->size == 1) {
            if (m->data[0] == 0)
                overlay_notice(NOTICE_NONE);
            else
                show_notice(s, m->data[0] == 1 ? NOTICE_LINK : NOTICE_CAPTURE, SDL_GetTicksNS());
        } else if (m->kind == 's') {
            parse_stats(m->data, m->size, &s->net);
        } else if (m->kind == 'n') {
            uint64_t at;
            memcpy(&at, m->data + 1, 8);
            show_notice(s, m->data[0], at);
        }
        free(m);
    }
}

static void stats_text(const struct session *s, double fps, double rx_fps, double kbps, double ms, int path) {
    char text[512];
    int w, h;
    render_video_size(&w, &h);
    if (s->net.valid && s->net.kbps)
        kbps = s->net.kbps;
    int n = SDL_snprintf(text, sizeof(text),
                         "STREAM  ·  %d×%d  ·  %s  ·  %s  ·  %s\nFPS     %.1f rx  ·  %.1f tela\n"
                         "Taxa    %.1f Mbps  ·  Quadro %.1f ms  ·  Substituídos %u",
                         w, h, decoder_name(path), render_transfer(), render_renderer(), rx_fps, fps,
                         kbps / 1000.0, ms, decoder_superseded());
    if (s->net.valid && n > 0 && (size_t)n < sizeof(text)) {
        double total = (double)s->net.delivered + s->net.lost;
        n += SDL_snprintf(text + n, sizeof(text) - (size_t)n,
                          "\nRede    %.1f ms RTT  ·  Perda %.1f%% (%u)  ·  FEC %u", s->net.rtt_us / 1000.0,
                          total > 0 ? s->net.lost * 100.0 / total : 0.0, s->net.lost, s->net.recovered);
    }
    if (n > 0 && (size_t)n < sizeof(text))
        SDL_snprintf(text + n, sizeof(text) - (size_t)n,
                     "\nCtrl+Alt+Shift+O estatísticas  ·  X tela cheia  ·  Z liberar mouse");
    overlay_stats(text);
}

static int ignore_x11_error(void *display, void *event) {
    (void)display;
    (void)event;
    return 0;
}

// Xlib ends the program on any refused request, and one about a window of another program is refused
// when that window has just closed. A lost connection still ends the program.
static void survive_x11_errors(void) {
    const char *driver = SDL_GetCurrentVideoDriver();
    if (!driver || strcmp(driver, "x11"))
        return;
    SDL_SharedObject *x11 = SDL_LoadObject("libX11.so.6"); // the copy SDL already uses
    if (!x11)
        return;
    typedef int (*handler)(void *, void *);
    handler (*set)(handler) = (handler(*)(handler))SDL_LoadFunction(x11, "XSetErrorHandler");
    if (set)
        set(ignore_x11_error);
}

static bool in_gamescope(void) {
    return getenv("GAMESCOPE_WAYLAND_DISPLAY") || env_is_one("SteamDeck");
}

static int play(void) {
    struct source source = {.raw = getenv("STREAM_RAW_INPUT") != NULL,
                            .mkv = env_is_one("STREAM_CONTAINER_MKV"),
                            .listen = !getenv("STREAM_LISTEN") || strcmp(getenv("STREAM_LISTEN"), "0")};
    SDL_SetHint(SDL_HINT_APP_NAME, "Stream");
    SDL_SetHint(SDL_HINT_APP_ID, "stream");
    // Keys and clicks of the focusing click belong to the session.
    SDL_SetHint(SDL_HINT_MOUSE_FOCUS_CLICKTHROUGH, "1");
    SDL_SetHint(SDL_HINT_VIDEO_ALLOW_SCREENSAVER, "0");
    // Alt+F4 and Alt+Tab belong to the host when the keyboard is grabbed.
    SDL_SetHint(SDL_HINT_WINDOWS_CLOSE_ON_ALT_F4, "0");
    if (!SDL_Init(SDL_INIT_VIDEO | SDL_INIT_EVENTS)) {
        SAY("player_error=video %s\n", SDL_GetError());
        return 1;
    }
    survive_x11_errors();
    if (!source.raw && source.listen && !SDL_InitSubSystem(SDL_INIT_AUDIO))
        SAY("player_audio=unavailable\n");
    wake_event = SDL_RegisterEvents(1);
    if (!render_init(env_is_one("STREAM_FULLSCREEN") || in_gamescope(), env_is_one("STREAM_VSYNC"))) {
        SAY("player_error=window %s\n", SDL_GetError());
        render_quit();
        SDL_Quit();
        return 1;
    }
    SDL_DisableScreenSaver();
    input_init();
    bool desktop = env_is_one("STREAM_DESKTOP_INPUT");
    pads_init(desktop && env_is_one("STREAM_VIRTUAL_PAD"), !desktop && env_is_one("STREAM_PAD"));

    pthread_t reader, sockets;
    bool have_sockets = !pthread_create(&sockets, NULL, read_sockets, NULL);
    if (!decoder_start() || pthread_create(&reader, NULL, read_input, &source)) {
        SAY("player_error=thread\n");
        return 1;
    }

    const bool metrics = env_is_one("STREAM_METRICS") || env_is_one("STREAM_OVERLAY");
    const bool trace = env_is_one("STREAM_TRACE");
    struct session s = {.announce = true};
    uint64_t start = now_ms(), second = start, shown = 0, shown_before = 0, rx_before = 0, bytes_before = 0;
    bool waiting_told = false, timeout_told = false, error_told = false, clear_toast = false;
    char line[160] = "", told[160] = "";
    double frame_ms = 0;
    int path = PATH_SOFTWARE, render_errors = 0, status = 0;

    for (;;) {
        uint64_t now = now_ms(), wake = now + 50;
        uint64_t deadlines[3] = {input_deadline(), pads_deadline(), overlay_deadline()};
        for (int i = 0; i < 3; i++)
            if (deadlines[i] && deadlines[i] < wake)
                wake = deadlines[i];
        SDL_Event e;
        bool closed = false;
        // A picture waiting to be drawn does not wait for events.
        bool got = SDL_WaitEventTimeout(&e, render_is_dirty() || wake <= now ? 0 : (Sint32)(wake - now));
        for (int i = 0; got && i < 256; i++) {
            if (e.type == SDL_EVENT_QUIT || e.type == SDL_EVENT_WINDOW_CLOSE_REQUESTED)
                closed = true;
            input_event(&e);
            pads_event(&e);
            got = SDL_PollEvent(&e);
        }
        if (closed)
            break;
        handle_messages(&s);

        bool ended = decoder_done();
        int frame_path = path;
        AVFrame *frame = decoder_take(&frame_path);
        uint64_t arrived = 0;
        if (frame) {
            arrived = (uint64_t)frame->pts;
            if (render_frame(frame)) {
                render_errors = 0;
                path = frame_path;
            } else {
                arrived = 0;
                if (++render_errors == 5 && !timeout_told) {
                    timeout_told = true;
                    SAY("player_video_timeout=1 reason=gpu_errors\n");
                }
            }
        }
        if (arrived && overlay_current_notice() && arrived > s.notice_at) {
            overlay_notice(NOTICE_NONE);
            clear_toast = true;
        }
        if (arrived && (waiting_told || error_told)) {
            waiting_told = error_told = false;
            clear_toast = true;
        }
        if (clear_toast && input_active())
            overlay_toast_clear();
        clear_toast = false;

        now = now_ms();
        input_tick(now);
        pads_tick(now, input_active());
        overlay_tick(now);

        if (!shown && !waiting_told && !ended && now - start >= WAITING_TOAST_MS) {
            waiting_told = true;
            SAY("player_no_video_frames=1\n");
            overlay_toast(decoder_errors() ? "Erro ao decodificar vídeo — verifique codec/4:4:4"
                                           : "Aguardando vídeo do host…",
                          0);
        }
        if (!error_told && decoder_errors() >= 6) {
            error_told = true;
            overlay_toast("Erro ao decodificar vídeo — verifique codec/4:4:4", 0);
        }
        if (!shown && !timeout_told && !ended && !decoder_failed() && now - start >= VIDEO_TIMEOUT_MS) {
            timeout_told = true;
            SAY("player_video_timeout=1 reason=%s\n", atomic_load(&stream_packets) ? "no_picture" : "no_packets");
        }

        if (now - second >= 1000) {
            double dt = (now - second) / 1000.0;
            uint64_t rx = atomic_load(&stream_packets), bytes = atomic_load(&stream_bytes);
            double fps = (shown - shown_before) / dt;
            stats_text(&s, fps, (rx - rx_before) / dt, (bytes - bytes_before) * 8 / dt / 1000.0, frame_ms, path);
            if (metrics && shown != shown_before)
                SAY("video_tick=%llu fps=%.2f drops=%u\n", (unsigned long long)shown, fps, decoder_superseded());
            second = now;
            shown_before = shown;
            rx_before = rx;
            bytes_before = bytes;
        }

        if (render_is_dirty()) {
            if (!render_present())
                render_errors++;
            if (arrived) {
                shown++;
                frame_ms = (SDL_GetTicksNS() - arrived) / 1e6;
                if (trace)
                    SAY("PRES %llu %.3f\n", (unsigned long long)shown, frame_ms);
                SDL_snprintf(line, sizeof(line), "linux_player backend=%s renderer=%s decoder=%s transfer=%s",
                             render_backend(), render_renderer(), decoder_name(path), render_transfer());
                if (strcmp(line, told)) {
                    SDL_strlcpy(told, line, sizeof(told));
                    SAY("%s\n", line);
                }
                if (s.announce) {
                    s.announce = false;
                    int w, h;
                    render_video_size(&w, &h);
                    SAY("first_frame_rendered=1 size=%dx%d\n", w, h);
                }
            }
        }

        if (ended && !frame) {
            // Every decoder refused the stream, or it was not one we understand.
            status = decoder_failed() || atomic_load(&input_failed) ? 1 : 0;
            break;
        }
    }

    atomic_store(&quit_requested, true);
    input_shutdown();
    decoder_stop();
    pthread_join(reader, NULL);
    if (have_sockets)
        pthread_join(sockets, NULL);
    for (struct message *m = take_messages(), *next; m; m = next) {
        next = m->next;
        free(m);
    }
    SAY("decoded=%u presented=%llu superseded=%u\n", decoder_count(), (unsigned long long)shown,
        decoder_superseded());
    pads_quit();
    wake_event = 0;
    render_quit();
    SDL_Quit();
    return status;
}

int main(int argc, char **argv) {
    signal(SIGPIPE, SIG_IGN);
    av_log_set_level(env_is_one("STREAM_TRACE") ? AV_LOG_INFO : AV_LOG_FATAL);
    if (argc > 1 && !strcmp(argv[1], "--self-test"))
        return self_test();
    if (argc > 2 && !strcmp(argv[1], "--self-test-dmabuf"))
        return self_test_dmabuf(argv[2]);
    decoder_first_path(getenv("STREAM_LINUX_DECODER"));
    return play();
}
