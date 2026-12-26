// Game controllers: four stable XInput-style slots in desktop sessions, one folded into the
// pointer record in game sessions, and vibration. Timing as access/src/pad.rs.
#include "player.h"

#define AXES_MS 4
#define RESEND_MS 33
#define IDLE_MS 1000
#define RUMBLE_MS 500
#define NEVER UINT64_MAX

struct cadence {
    uint8_t sent[PAD_STATE];
    uint64_t at, wake;
    int copies;
};

// On resume, held controls are sampled once and each comes back after its own release.
struct gate {
    bool resume;
    uint32_t blocked;
};

static struct slot {
    SDL_Gamepad *pad;
    SDL_JoystickID id;
    uint32_t seq;
    struct cadence cadence;
    struct gate gate;
    uint64_t rumble_at;
} slots[4];

static bool virtual_pads, simple_pad, focus;
static struct gate simple_gate;

static uint32_t filter(struct gate *g, uint32_t held) {
    g->blocked = g->resume ? held : g->blocked & held;
    g->resume = false;
    return held & ~g->blocked;
}

static bool any_held(const uint8_t *state) {
    for (int i = 1; i < PAD_STATE; i++)
        if (state[i])
            return state[0];
    return false;
}

static bool take(struct cadence *c, const uint8_t *state, uint64_t now) {
    if (memcmp(c->sent, state, PAD_STATE)) {
        // Bytes 0 to 2 are the attached flag and the buttons.
        if (!memcmp(c->sent, state, 3) && now < c->at + AXES_MS) {
            c->wake = c->at + AXES_MS;
            return false;
        }
        c->copies = any_held(state) ? 0 : 3;
    } else {
        if (now < c->wake)
            return false;
        if (c->copies)
            c->copies--;
    }
    memcpy(c->sent, state, PAD_STATE);
    c->at = now;
    c->wake = any_held(state) || c->copies ? now + RESEND_MS : state[0] ? now + IDLE_MS : NEVER;
    return true;
}

static uint8_t trigger(SDL_Gamepad *pad, SDL_GamepadAxis axis) {
    int v = SDL_GetGamepadAxis(pad, axis);
    return v <= 0 ? 0 : (uint8_t)((v * 255 + 16383) / 32767);
}

static void read_state(struct slot *s, uint8_t state[PAD_STATE]) {
    memset(state, 0, PAD_STATE);
    if (!s->pad)
        return;
    state[0] = 1;
    if (!focus)
        return;
    static const struct {
        SDL_GamepadButton button;
        uint16_t bit;
    } map[] = {
        {SDL_GAMEPAD_BUTTON_DPAD_UP, 0x0001},        {SDL_GAMEPAD_BUTTON_DPAD_DOWN, 0x0002},
        {SDL_GAMEPAD_BUTTON_DPAD_LEFT, 0x0004},      {SDL_GAMEPAD_BUTTON_DPAD_RIGHT, 0x0008},
        {SDL_GAMEPAD_BUTTON_START, 0x0010},          {SDL_GAMEPAD_BUTTON_BACK, 0x0020},
        {SDL_GAMEPAD_BUTTON_LEFT_STICK, 0x0040},     {SDL_GAMEPAD_BUTTON_RIGHT_STICK, 0x0080},
        {SDL_GAMEPAD_BUTTON_LEFT_SHOULDER, 0x0100},  {SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER, 0x0200},
        {SDL_GAMEPAD_BUTTON_GUIDE, 0x0400},          {SDL_GAMEPAD_BUTTON_SOUTH, 0x1000},
        {SDL_GAMEPAD_BUTTON_EAST, 0x2000},           {SDL_GAMEPAD_BUTTON_WEST, 0x4000},
        {SDL_GAMEPAD_BUTTON_NORTH, 0x8000},
    };
    uint32_t held = 0;
    for (size_t i = 0; i < sizeof(map) / sizeof(map[0]); i++)
        if (SDL_GetGamepadButton(s->pad, map[i].button))
            held |= map[i].bit;
    uint8_t left = trigger(s->pad, SDL_GAMEPAD_AXIS_LEFT_TRIGGER);
    uint8_t right = trigger(s->pad, SDL_GAMEPAD_AXIS_RIGHT_TRIGGER);
    held = filter(&s->gate, held | (uint32_t)(left != 0) << 16 | (uint32_t)(right != 0) << 17);
    put_be16(state + 1, (uint16_t)held);
    state[3] = held & 1u << 16 ? left : 0;
    state[4] = held & 1u << 17 ? right : 0;
    static const SDL_GamepadAxis axes[4] = {SDL_GAMEPAD_AXIS_LEFTX, SDL_GAMEPAD_AXIS_LEFTY,
                                            SDL_GAMEPAD_AXIS_RIGHTX, SDL_GAMEPAD_AXIS_RIGHTY};
    for (int i = 0; i < 4; i++) {
        int v = SDL_GetGamepadAxis(s->pad, axes[i]);
        // XInput counts up as positive.
        if (i & 1)
            v = SDL_clamp(-v, -32768, 32767);
        put_be16(state + 5 + 2 * i, (uint16_t)v);
    }
}

static void report(int i, uint64_t now) {
    uint8_t state[PAD_STATE], p[24];
    read_state(&slots[i], state);
    if (!take(&slots[i].cadence, state, now))
        return;
    pack_pad(p, ++slots[i].seq, (uint8_t)i, state);
    input_send(p);
}

static void stop_rumble(struct slot *s) {
    if (s->pad && s->rumble_at)
        SDL_RumbleGamepad(s->pad, 0, 0, 0);
    s->rumble_at = 0;
}

static void attach(SDL_JoystickID id) {
    for (int i = 0; i < 4; i++)
        if (slots[i].pad && slots[i].id == id)
            return;
    for (int i = 0; i < 4; i++) {
        if (slots[i].pad)
            continue;
        slots[i].pad = SDL_OpenGamepad(id);
        slots[i].id = id;
        return;
    }
}

void pads_event(const SDL_Event *event) {
    if (!virtual_pads && !simple_pad)
        return;
    if (event->type == SDL_EVENT_GAMEPAD_ADDED) {
        attach(event->gdevice.which);
    } else if (event->type == SDL_EVENT_GAMEPAD_REMOVED) {
        for (int i = 0; i < 4; i++) {
            if (!slots[i].pad || slots[i].id != event->gdevice.which)
                continue;
            SDL_CloseGamepad(slots[i].pad);
            slots[i].pad = NULL;
            slots[i].rumble_at = 0;
            slots[i].gate.resume = true;
            simple_gate.resume = true;
            if (virtual_pads)
                report(i, now_ms());
        }
    }
}

void pads_tick(uint64_t now, bool active) {
    focus = active;
    for (int i = 0; i < 4; i++) {
        struct slot *s = &slots[i];
        if (!active)
            s->gate.resume = true;
        if (s->rumble_at && (!active || now - s->rumble_at >= RUMBLE_MS))
            stop_rumble(s);
        if (virtual_pads)
            report(i, now);
    }
}

uint64_t pads_deadline(void) {
    uint64_t next = 0;
    for (int i = 0; i < 4; i++) {
        uint64_t wake = virtual_pads ? slots[i].cadence.wake : 0;
        if (slots[i].rumble_at && (!wake || slots[i].rumble_at + RUMBLE_MS < wake))
            wake = slots[i].rumble_at + RUMBLE_MS;
        if (wake && wake != NEVER && (!next || wake < next))
            next = wake;
    }
    return next;
}

// A vibration lasts while the computer keeps sending it.
void pads_rumble(uint8_t slot, uint8_t large, uint8_t small) {
    if (slot >= 4)
        return;
    struct slot *s = &slots[slot];
    if (!s->pad || !focus || (!large && !small)) {
        stop_rumble(s);
        return;
    }
    SDL_RumbleGamepad(s->pad, (Uint16)(large * 257), (Uint16)(small * 257), RUMBLE_MS);
    s->rumble_at = now_ms();
}

// As simplePad in macos/DesktopInput.h.
void pads_simple(bool active, uint8_t *keys, uint8_t *buttons, int *dx, int *dy) {
    SDL_Gamepad *g = NULL;
    for (int i = 0; i < 4 && !g; i++)
        g = slots[i].pad;
    if (!g || !active) {
        simple_gate.resume = true;
        return;
    }
    float x = SDL_GetGamepadAxis(g, SDL_GAMEPAD_AXIS_LEFTX) / 32767.0f;
    float y = -SDL_GetGamepadAxis(g, SDL_GAMEPAD_AXIS_LEFTY) / 32767.0f;
    uint32_t held = (uint32_t)(y > .3f) | (uint32_t)(x < -.3f) << 1 | (uint32_t)(y < -.3f) << 2 |
                    (uint32_t)(x > .3f) << 3 |
                    (uint32_t)SDL_GetGamepadButton(g, SDL_GAMEPAD_BUTTON_SOUTH) << 4 |
                    (uint32_t)SDL_GetGamepadButton(g, SDL_GAMEPAD_BUTTON_WEST) << 5 |
                    (uint32_t)SDL_GetGamepadButton(g, SDL_GAMEPAD_BUTTON_NORTH) << 6 |
                    (uint32_t)(trigger(g, SDL_GAMEPAD_AXIS_RIGHT_TRIGGER) > 127) << 8 |
                    (uint32_t)(trigger(g, SDL_GAMEPAD_AXIS_LEFT_TRIGGER) > 127) << 9;
    uint32_t allowed = filter(&simple_gate, held);
    *keys |= allowed & 127;
    *buttons |= (allowed >> 8) & 3;
    *dx = (int)(SDL_GetGamepadAxis(g, SDL_GAMEPAD_AXIS_RIGHTX) / 32767.0f * 12);
    *dy = (int)(SDL_GetGamepadAxis(g, SDL_GAMEPAD_AXIS_RIGHTY) / 32767.0f * 12);
}

void pads_init(bool virtual_slots, bool simple) {
    virtual_pads = virtual_slots;
    simple_pad = simple;
    memset(slots, 0, sizeof(slots));
    for (int i = 0; i < 4; i++)
        slots[i].cadence.wake = NEVER;
    if (!virtual_slots && !simple)
        return;
    // The state keeps flowing so neutral and release are exact when the window loses focus.
    SDL_SetHint(SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, "1");
    if (!SDL_InitSubSystem(SDL_INIT_GAMEPAD))
        SAY("player_gamepads=unavailable %s\n", SDL_GetError());
}

void pads_quit(void) {
    for (int i = 0; i < 4; i++) {
        struct slot *s = &slots[i];
        if (!s->pad)
            continue;
        stop_rumble(s);
        SDL_CloseGamepad(s->pad);
        s->pad = NULL;
        if (virtual_pads)
            report(i, now_ms());
    }
}
