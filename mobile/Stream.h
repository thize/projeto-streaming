#ifndef STREAM_MOBILE_H
#define STREAM_MOBILE_H
#include <stdint.h>
typedef struct Session Session;
// Call run once on a worker. Event data is borrowed until the callback returns.
// 1 address, 2 comparison, 3 credential (return 1 only after saving),
// 22 announces a room role change after acknowledgment.
// 23 ("retry") precedes error 8 only for transport timeout/reset after event 4.
// 20 measured video rate, 24 optional session target "<kbps> <initial|congestion|stable>".
// 25 gamepad rumble feedback [slot, left, right] (3 bytes).
// 27 computer capture interrupted ("on") and back ("off"), only on change.
// 21 queries HEVC Main support (return 0 for H.264 only).
// 4 session, 5 Annex B access unit, 6 stereo PCM16 48 kHz, 7 RTT, 8 error.
typedef int32_t (*StreamEvent)(void *, int32_t, const uint8_t *, int32_t);
int32_t stream_wake(const char *mac);
Session *stream_new(void);
// Choose the picture before stream_run. width or height 0: the size of the computer. kbps 0: automatic.
// Without this call, or with an invalid value: 1920x1080, 60 fps, automatic. Guests ignore it.
void stream_profile(Session *, uint16_t width, uint16_t height, uint16_t fps, uint32_t kbps);
// Ask for a keyframe once after dropping pictures or restarting the decoder. No effect on reliable video.
void stream_keyframe(Session *);
// Choose how this device appears on the computer, before stream_run. id: 32 hexadecimal digits kept by the app.
void stream_device(Session *, const char *name, const char *id);
// credential: empty asks for approval, "hp:<password>" enters with the password set on the computer
// (event 3 delivers the credential to keep, unless the computer only shares by password),
// "pw:<password>" only watches, anything else is a saved credential.
void stream_run(Session *, const char *address, const char *credential, void *, StreamEvent);
void stream_input(Session *, int32_t x, int32_t y, uint8_t buttons, uint8_t keys, uint8_t absolute);
// Queue Xbox 360 gamepad state (packet type 7) for slot 0..3. attached == 0 unplugs it from the host.
// Report changes only: the session repeats held controls and keep-alives. Returns 1 if queued, 0 otherwise.
int32_t stream_gamepad(Session *, uint8_t slot, uint8_t attached, uint16_t buttons, uint8_t lt, uint8_t rt, int16_t lx, int16_t ly, int16_t rx, int16_t ry);
// Queue Set 1 scancode (packet type 16) for desktop (DTP1) sessions; dropped on non-desktop sessions.
// scan must be 1..0x7E; extended != 0 sets E0 (0x80); pressed != 0 for key down. Returns 1 if queued, 0 otherwise.
int32_t stream_key_scancode(Session *, uint16_t scan, uint8_t extended, uint8_t pressed);
// Queue a turn of the mouse wheel (packet type 17) for desktop (DTP1) sessions; dropped on non-desktop sessions.
// 120 is one notch. Positive vertical scrolls up, positive horizontal scrolls right. Returns 1 if queued, 0 otherwise.
int32_t stream_scroll(Session *, int16_t vertical, int16_t horizontal);
// Report from the UI thread, at least every 150 ms, that the interface is alive and focused:
// held keys stay down only meanwhile. focused == 0 releases every key and button.
void stream_input_alive(Session *, uint8_t focused);
// Event 26 reports the sound packets lost and late, as text for the statistics.
// Event 10 queries local mic consent, 11 reports host consent ("on"/"off").
// Revoke queued and future capture for this session. Bit 1 microphone, bit 2 camera.
// Data already being transmitted cannot be recalled.
void stream_revoke_capture(Session *, uint8_t mask);
void stream_voice(Session *, const int16_t *mono240);
// 12 queries text consent, 13 reports acceptance, 14 supplies a text preview.
int32_t stream_text(Session *, const uint8_t *, int32_t);
// 15/16 query camera and catalog consent, 17/19 return status, 18 receives JSON names or state.
// Index range 0..23. A nonzero result confirms queuing only.
// EXT1 kind 16: index for open/resume, 32+index for graceful close.
int32_t stream_launch(Session *, uint8_t index);
int32_t stream_close_app(Session *, uint8_t index);
int32_t stream_preview(Session *, const uint8_t *bgra, int32_t length);
// Queue a JPEG frame (4..65535 bytes, SOI FF D8) for virtual camera (EXT1 kind 8), gated by camera consent.
// Returns 1 if queued, 0 otherwise.
int32_t stream_camera_virtual(Session *, const uint8_t *jpeg, int32_t length);
void stream_stop(Session *);
// Free only after run has returned and no other call is in progress.
void stream_free(Session *);
#endif
