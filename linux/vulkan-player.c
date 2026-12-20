// Linux live sink for the stream client's ffplay command. No disk or URL input.
// Software decode and explicit CPU upload. Hardware decode stays with ffplay.
#include <SDL3/SDL.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>
#include <poll.h>
#include <errno.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static SDL_Window *window;
static SDL_Renderer *renderer;
static SDL_Texture *texture;
static SDL_AudioStream *audio;
static struct SwsContext *scale;
static SwrContext *resample;
static AVChannelLayout audio_layout;
static int audio_format, audio_rate;
static bool quit;
static int width, height;
static int64_t frames, samples;

static bool events(void) {
    SDL_Event e;
    while (SDL_PollEvent(&e)) {
        if (e.type == SDL_EVENT_QUIT || (e.type == SDL_EVENT_KEY_DOWN && e.key.key == SDLK_ESCAPE))
            quit = true;
        if (e.type == SDL_EVENT_KEY_DOWN && !e.key.repeat && e.key.key == SDLK_F)
            SDL_SetWindowFullscreen(window, !(SDL_GetWindowFlags(window) & SDL_WINDOW_FULLSCREEN));
    }
    return !quit;
}

static int read_input(void *unused, uint8_t *data, int size) {
    (void)unused;
    struct pollfd fd = {.fd = STDIN_FILENO, .events = POLLIN};
    while (events()) {
        int ready = poll(&fd, 1, 25);
        if (!ready || (ready < 0 && errno == EINTR))
            continue;
        if (ready < 0)
            return AVERROR(errno);
        ssize_t n = read(fd.fd, data, size);
        if (n < 0 && errno == EINTR)
            continue;
        return n < 0 ? AVERROR(errno) : n ? (int)n : AVERROR_EOF;
    }
    return AVERROR_EXIT;
}

static bool video_frame(AVFrame *frame) {
    int w = frame->width, h = frame->height;
    if (w < 1 || h < 1 || w > 8192 || h > 8192 || (int64_t)w * h > 33554432)
        return false;
    if (!texture || w != width || h != height) {
        SDL_DestroyTexture(texture);
        texture = SDL_CreateTexture(renderer, SDL_PIXELFORMAT_RGBA32, SDL_TEXTUREACCESS_STREAMING, w, h);
        if (!texture || !SDL_SetRenderLogicalPresentation(renderer, w, h, SDL_LOGICAL_PRESENTATION_LETTERBOX))
            return false;
        width = w;
        height = h;
    }
    scale = sws_getCachedContext(scale, w, h, frame->format, w, h, AV_PIX_FMT_RGBA, SWS_FAST_BILINEAR, NULL,
                                 NULL, NULL);
    if (!scale)
        return false;
    if (frame->colorspace == AVCOL_SPC_BT709 || frame->colorspace == AVCOL_SPC_SMPTE170M) {
        const int *matrix =
            sws_getCoefficients(frame->colorspace == AVCOL_SPC_BT709 ? SWS_CS_ITU709 : SWS_CS_ITU601);
        sws_setColorspaceDetails(scale, matrix, frame->color_range == AVCOL_RANGE_JPEG, matrix, 1, 0, 65536,
                                 65536);
    }
    void *pixels;
    int pitch;
    if (!SDL_LockTexture(texture, NULL, &pixels, &pitch))
        return false;
    uint8_t *planes[4] = {pixels};
    int strides[4] = {pitch};
    int rows = sws_scale(scale, (const uint8_t *const *)frame->data, frame->linesize, 0, h, planes, strides);
    SDL_UnlockTexture(texture);
    if (rows != h || !SDL_RenderClear(renderer) || !SDL_RenderTexture(renderer, texture, NULL, NULL))
        return false;
#ifdef STREAM_TEST_READBACK
    if (!frames) {
        SDL_Surface *image = SDL_RenderReadPixels(renderer, NULL);
        if (!image)
            return false;
        int min = 255, max = 0;
        for (int y = 0; y < image->h; y += 16)
            for (int x = 0; x < image->w; x += 16) {
                Uint8 r, g, b, a;
                if (!SDL_ReadSurfacePixel(image, x, y, &r, &g, &b, &a))
                    return false;
                if (r < min)
                    min = r;
                if (r > max)
                    max = r;
            }
        SDL_DestroySurface(image);
        if (max - min < 100)
            return false;
        fprintf(stderr, "Vulkan readback OK\n");
    }
#endif
    if (!SDL_RenderPresent(renderer))
        return false;
    frames++;
    return true;
}

static bool audio_frame(AVFrame *frame) {
    if (!audio)
        return true;
    if (resample && (frame->format != audio_format || frame->sample_rate != audio_rate ||
                     av_channel_layout_compare(&audio_layout, &frame->ch_layout) != 0)) {
        swr_free(&resample);
        av_channel_layout_uninit(&audio_layout);
        SDL_ClearAudioStream(audio);
    }
    if (!resample) {
        if (av_channel_layout_copy(&audio_layout, &frame->ch_layout) < 0)
            return false;
        audio_format = frame->format;
        audio_rate = frame->sample_rate;
        AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO;
        if (swr_alloc_set_opts2(&resample, &stereo, AV_SAMPLE_FMT_FLT, 48000, &frame->ch_layout,
                                frame->format, frame->sample_rate, 0, NULL) < 0 ||
            swr_init(resample) < 0)
            return false;
    }
    float pcm[8192 * 2];
    uint8_t *out = (uint8_t *)pcm;
    int count = swr_convert(resample, &out, 8192, (const uint8_t **)frame->extended_data, frame->nb_samples);
    if (count < 0)
        return false;
    if (SDL_GetAudioStreamQueued(audio) > 48000 * 8 / 4)
        SDL_ClearAudioStream(audio);
    samples += count;
    return SDL_PutAudioStreamData(audio, pcm, count * 8);
}

static AVCodecContext *decoder(AVFormatContext *input, int index) {
    if (index < 0)
        return NULL;
    AVCodecParameters *p = input->streams[index]->codecpar;
    const AVCodec *codec = avcodec_find_decoder(p->codec_id);
    if (!codec)
        return NULL;
    AVCodecContext *ctx = avcodec_alloc_context3(codec);
    if (!ctx)
        return NULL;
    ctx->flags |= AV_CODEC_FLAG_LOW_DELAY;
    ctx->thread_type = FF_THREAD_SLICE;
    ctx->max_pixels = 33554432;
    if (avcodec_parameters_to_context(ctx, p) < 0 || avcodec_open2(ctx, codec, NULL) < 0)
        avcodec_free_context(&ctx);
    return ctx;
}

static bool decode(AVCodecContext *ctx, AVPacket *packet, AVFrame *frame) {
    if (avcodec_send_packet(ctx, packet) < 0)
        return false;
    int rc;
    while ((rc = avcodec_receive_frame(ctx, frame)) >= 0) {
        if (!events() || !(ctx->codec_type == AVMEDIA_TYPE_VIDEO ? video_frame(frame) : audio_frame(frame)))
            return false;
        av_frame_unref(frame);
    }
    return rc == AVERROR(EAGAIN) || rc == AVERROR_EOF;
}

static void shutdown_player(void) {
    sws_freeContext(scale);
    swr_free(&resample);
    av_channel_layout_uninit(&audio_layout);
    SDL_DestroyAudioStream(audio);
    SDL_DestroyTexture(texture);
    SDL_DestroyRenderer(renderer);
    SDL_DestroyWindow(window);
    SDL_Quit();
}

int main(int argc, char **argv) {
    if (argc == 2 && !strcmp(argv[1], "--check-libraries"))
        return 0;
    const char *format = NULL;
    bool hw = false;
    for (int i = 1; i < argc; ++i) {
        if (!strcmp(argv[i], "-f") && i + 1 < argc)
            format = argv[++i];
        if (!strcmp(argv[i], "-hwaccel"))
            hw = true;
    }
    const AVInputFormat *demux = format && (!strcmp(format, "mpegts") || !strcmp(format, "matroska"))
                                     ? av_find_input_format(format)
                                     : NULL;
    if (!hw && demux && SDL_Init(SDL_INIT_VIDEO)) {
        window = SDL_CreateWindow("Stream · Vulkan · CPU upload", 960, 540,
                                  SDL_WINDOW_RESIZABLE | SDL_WINDOW_VULKAN);
        if (window)
            renderer = SDL_CreateRenderer(window, "vulkan");
    }
    if (!renderer) {
        fprintf(stderr, "Stream: ffplay fallback before reading stdin (%s)\n",
                hw ? "hardware decoding" : SDL_GetError());
        shutdown_player();
        const char *fallback = getenv("STREAM_SYSTEM_FFPLAY");
        if (fallback && fallback[0] == '/')
            execv(fallback, argv);
        return 1;
    }
    fprintf(stderr, "Stream: renderer=%s display=%s upload=cpu\n", SDL_GetRendererName(renderer),
            SDL_GetCurrentVideoDriver());
    AVFormatContext *input = avformat_alloc_context();
    AVIOContext *io = avio_alloc_context(av_malloc(32768), 32768, 0, NULL, read_input, NULL, NULL);
    AVPacket *packet = av_packet_alloc();
    AVFrame *frame = av_frame_alloc();
    AVCodecContext *video = NULL, *sound = NULL;
    bool ok = false;
    if (!input || !io || !io->buffer || !packet || !frame)
        goto done;
    input->pb = io;
    input->probesize = 131072;
    input->max_analyze_duration = 250000;
    if (avformat_open_input(&input, NULL, demux, NULL) < 0 || avformat_find_stream_info(input, NULL) < 0)
        goto done;
    int vi = av_find_best_stream(input, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
    int ai = av_find_best_stream(input, AVMEDIA_TYPE_AUDIO, -1, -1, NULL, 0);
    video = decoder(input, vi);
    if (!video)
        goto done;
    const char *listen = getenv("STREAM_LISTEN");
    if (ai >= 0 && (!listen || strcmp(listen, "0")) && SDL_InitSubSystem(SDL_INIT_AUDIO)) {
        sound = decoder(input, ai);
        SDL_AudioSpec spec = {.format = SDL_AUDIO_F32, .channels = 2, .freq = 48000};
        if (sound)
            audio = SDL_OpenAudioDeviceStream(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec, NULL, NULL);
        if (audio)
            SDL_ResumeAudioStreamDevice(audio);
        else
            fprintf(stderr, "Stream: audio unavailable, continuing video\n");
    }
    int rc;
    while ((rc = av_read_frame(input, packet)) >= 0) {
        AVCodecContext *ctx = packet->stream_index == vi ? video : packet->stream_index == ai ? sound : NULL;
        if (ctx && !decode(ctx, packet, frame))
            goto done;
        av_packet_unref(packet);
    }
    ok = rc == AVERROR_EOF && decode(video, NULL, frame) && frames > 0;
done:
    fprintf(stderr, "Stream: frames=%" PRId64 " audio_samples=%" PRId64 "\n", frames, samples);
    if (!ok && !quit)
        fprintf(stderr, "Stream: playback failed (%s)\n", SDL_GetError());
    avcodec_free_context(&video);
    avcodec_free_context(&sound);
    av_frame_free(&frame);
    av_packet_free(&packet);
    avformat_close_input(&input);
    if (io)
        av_freep(&io->buffer);
    avio_context_free(&io);
    shutdown_player();
    return ok || quit ? 0 : 1;
}
