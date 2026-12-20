#ifndef STREAM_MOBILE_H
#define STREAM_MOBILE_H
#include <stdint.h>
typedef struct Session Session;
// Call run once on a worker. Event data is borrowed until the callback returns.
// 1 address, 2 comparison, 3 credential (return 1 only after saving),
// 22 announces a room role change after acknowledgment.
// 23 ("retry") precedes error 8 only for transport timeout/reset after event 4.
// 20 measured video rate, 24 optional session target "<kbps> <initial|congestion|stable>".
// 21 queries HEVC Main support (return 0 for H.264 only).
// 4 session, 5 Annex B access unit, 6 stereo PCM16 48 kHz, 7 RTT, 8 error.
typedef int32_t (*StreamEvent)(void *, int32_t, const uint8_t *, int32_t);
int32_t stream_wake(const char *mac);
Session *stream_new(void);
void stream_run(Session *, const char *address, const char *credential, void *, StreamEvent);
void stream_input(Session *, int32_t x, int32_t y, uint8_t buttons, uint8_t keys, uint8_t absolute);
// Event 10 queries local mic consent, 11 reports host consent ("on"/"off").
// Revoke queued and future capture for this session. Bit 1 microphone, bit 2 camera.
// Data already being transmitted cannot be recalled.
void stream_revoke_capture(Session *, uint8_t mask);
void stream_voice(Session *, const int16_t *mono240);
// 12 queries text consent, 13 reports acceptance, 14 supplies a text preview.
int32_t stream_text(Session *, const uint8_t *, int32_t);
// 15/16 query preview and catalog consent, 17/19 return status, 18 receives JSON names or state.
// Index range 0..23. A nonzero result confirms queuing only.
// EXT1 kind 16: index for open/resume, 32+index for graceful close.
int32_t stream_launch(Session *, uint8_t index);
int32_t stream_close_app(Session *, uint8_t index);
int32_t stream_preview(Session *, const uint8_t *bgra, int32_t length);
void stream_stop(Session *);
// Free only after run has returned and no other call is in progress.
void stream_free(Session *);
#endif
