// Toasts, the notice card and the statistics, with a small bitmap font drawn for this player so
// Portuguese accents need no font file.
#include "player.h"

#define GLYPH_W 5
#define GLYPH_H 11 // rows 0-1 accents, 2-8 body, 9-10 descenders

enum mark { MARK_NONE, MARK_ACUTE, MARK_GRAVE, MARK_HAT, MARK_TILDE, MARK_CEDILLA };

// Body rows 2..10, one string each, '#' is ink. Trailing blank rows are left out.
struct glyph {
    uint32_t code;
    const char *rows[9];
};

static const struct glyph glyphs[] = {
    {'!', {"..#..", "..#..", "..#..", "..#..", "..#..", ".....", "..#.."}},
    {'"', {".#.#.", ".#.#."}},
    {'#', {".#.#.", ".#.#.", "#####", ".#.#.", "#####", ".#.#.", ".#.#."}},
    {'%', {"##..#", "##.#.", "...#.", "..#..", ".#...", ".#.##", "#..##"}},
    {'\'', {"..#..", "..#.."}},
    {'(', {"...#.", "..#..", ".#...", ".#...", ".#...", "..#..", "...#."}},
    {')', {".#...", "..#..", "...#.", "...#.", "...#.", "..#..", ".#..."}},
    {'+', {".....", "..#..", "..#..", "#####", "..#..", "..#.."}},
    {',', {".....", ".....", ".....", ".....", ".....", "..#..", "..#..", ".#..."}},
    {'-', {".....", ".....", ".....", ".###."}},
    {'.', {".....", ".....", ".....", ".....", ".....", ".....", "..#.."}},
    {'/', {"....#", "....#", "...#.", "..#..", ".#...", "#....", "#...."}},
    {'0', {".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###."}},
    {'1', {"..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###."}},
    {'2', {".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####"}},
    {'3', {"####.", "....#", "....#", ".###.", "....#", "....#", "####."}},
    {'4', {"...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#."}},
    {'5', {"#####", "#....", "####.", "....#", "....#", "#...#", ".###."}},
    {'6', {"..##.", ".#...", "#....", "####.", "#...#", "#...#", ".###."}},
    {'7', {"#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#..."}},
    {'8', {".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###."}},
    {'9', {".###.", "#...#", "#...#", ".####", "....#", "...#.", ".##.."}},
    {':', {".....", ".....", "..#..", ".....", ".....", "..#.."}},
    {';', {".....", ".....", "..#..", ".....", ".....", "..#..", "..#..", ".#..."}},
    {'<', {"...#.", "..#..", ".#...", "#....", ".#...", "..#..", "...#."}},
    {'=', {".....", ".....", "#####", ".....", "#####"}},
    {'>', {".#...", "..#..", "...#.", "....#", "...#.", "..#..", ".#..."}},
    {'?', {".###.", "#...#", "....#", "...#.", "..#..", ".....", "..#.."}},
    {'A', {".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"}},
    {'B', {"####.", "#...#", "#...#", "####.", "#...#", "#...#", "####."}},
    {'C', {".###.", "#...#", "#....", "#....", "#....", "#...#", ".###."}},
    {'D', {"###..", "#..#.", "#...#", "#...#", "#...#", "#..#.", "###.."}},
    {'E', {"#####", "#....", "#....", "####.", "#....", "#....", "#####"}},
    {'F', {"#####", "#....", "#....", "####.", "#....", "#....", "#...."}},
    {'G', {".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".####"}},
    {'H', {"#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"}},
    {'I', {".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###."}},
    {'J', {"..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##.."}},
    {'K', {"#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#"}},
    {'L', {"#....", "#....", "#....", "#....", "#....", "#....", "#####"}},
    {'M', {"#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#"}},
    {'N', {"#...#", "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#"}},
    {'O', {".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."}},
    {'P', {"####.", "#...#", "#...#", "####.", "#....", "#....", "#...."}},
    {'Q', {".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#"}},
    {'R', {"####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"}},
    {'S', {".####", "#....", "#....", ".###.", "....#", "....#", "####."}},
    {'T', {"#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."}},
    {'U', {"#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."}},
    {'V', {"#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#.."}},
    {'W', {"#...#", "#...#", "#...#", "#.#.#", "#.#.#", "#.#.#", ".#.#."}},
    {'X', {"#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#"}},
    {'Y', {"#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#.."}},
    {'Z', {"#####", "....#", "...#.", "..#..", ".#...", "#....", "#####"}},
    {'[', {".###.", ".#...", ".#...", ".#...", ".#...", ".#...", ".###."}},
    {']', {".###.", "...#.", "...#.", "...#.", "...#.", "...#.", ".###."}},
    {'_', {".....", ".....", ".....", ".....", ".....", ".....", "#####"}},
    {'a', {".....", ".....", ".###.", "....#", ".####", "#...#", ".####"}},
    {'b', {"#....", "#....", "#.##.", "##..#", "#...#", "#...#", "####."}},
    {'c', {".....", ".....", ".###.", "#....", "#....", "#...#", ".###."}},
    {'d', {"....#", "....#", ".##.#", "#..##", "#...#", "#...#", ".####"}},
    {'e', {".....", ".....", ".###.", "#...#", "#####", "#....", ".###."}},
    {'f', {"..##.", ".#..#", ".#...", "###..", ".#...", ".#...", ".#..."}},
    {'g', {".....", ".....", ".####", "#...#", "#...#", ".####", "....#", "#...#", ".###."}},
    {'h', {"#....", "#....", "#.##.", "##..#", "#...#", "#...#", "#...#"}},
    {'i', {"..#..", ".....", ".##..", "..#..", "..#..", "..#..", ".###."}},
    {'j', {"...#.", ".....", "..##.", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##.."}},
    {'k', {"#....", "#....", "#..#.", "#.#..", "##...", "#.#..", "#..#."}},
    {'l', {".##..", "..#..", "..#..", "..#..", "..#..", "..#..", ".###."}},
    {'m', {".....", ".....", "##.#.", "#.#.#", "#.#.#", "#.#.#", "#.#.#"}},
    {'n', {".....", ".....", "#.##.", "##..#", "#...#", "#...#", "#...#"}},
    {'o', {".....", ".....", ".###.", "#...#", "#...#", "#...#", ".###."}},
    {'p', {".....", ".....", "####.", "#...#", "#...#", "####.", "#....", "#....", "#...."}},
    {'q', {".....", ".....", ".####", "#...#", "#...#", ".####", "....#", "....#", "....#"}},
    {'r', {".....", ".....", "#.##.", "##..#", "#....", "#....", "#...."}},
    {'s', {".....", ".....", ".####", "#....", ".###.", "....#", "####."}},
    {'t', {".#...", ".#...", "###..", ".#...", ".#...", ".#..#", "..##."}},
    {'u', {".....", ".....", "#...#", "#...#", "#...#", "#..##", ".##.#"}},
    {'v', {".....", ".....", "#...#", "#...#", "#...#", ".#.#.", "..#.."}},
    {'w', {".....", ".....", "#...#", "#...#", "#.#.#", "#.#.#", ".#.#."}},
    {'x', {".....", ".....", "#...#", ".#.#.", "..#..", ".#.#.", "#...#"}},
    {'y', {".....", ".....", "#...#", "#...#", "#...#", ".####", "....#", "#...#", ".###."}},
    {'z', {".....", ".....", "#####", "...#.", "..#..", ".#...", "#####"}},
    {'|', {"..#..", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."}},
    {0x00b7, {".....", ".....", ".....", "..#.."}},                                     // middle dot
    {0x00d7, {".....", "#...#", ".#.#.", "..#..", ".#.#.", "#...#"}},                   // times
    {0x2014, {".....", ".....", ".....", "#####"}},                                     // em dash
    {0x2026, {".....", ".....", ".....", ".....", ".....", ".....", "#.#.#"}},          // ellipsis
    {0x0131, {".....", ".....", ".##..", "..#..", "..#..", "..#..", ".###."}},          // dotless i
};

struct accented {
    uint32_t code;
    char base;
    enum mark mark;
};

static const struct accented accents[] = {
    {0xc0, 'A', MARK_GRAVE}, {0xc1, 'A', MARK_ACUTE}, {0xc2, 'A', MARK_HAT},   {0xc3, 'A', MARK_TILDE},
    {0xc7, 'C', MARK_CEDILLA}, {0xc9, 'E', MARK_ACUTE}, {0xca, 'E', MARK_HAT}, {0xcd, 'I', MARK_ACUTE},
    {0xd3, 'O', MARK_ACUTE}, {0xd4, 'O', MARK_HAT},   {0xd5, 'O', MARK_TILDE}, {0xda, 'U', MARK_ACUTE},
    {0xe0, 'a', MARK_GRAVE}, {0xe1, 'a', MARK_ACUTE}, {0xe2, 'a', MARK_HAT},   {0xe3, 'a', MARK_TILDE},
    {0xe7, 'c', MARK_CEDILLA}, {0xe9, 'e', MARK_ACUTE}, {0xea, 'e', MARK_HAT}, {0xed, 'i', MARK_ACUTE},
    {0xf3, 'o', MARK_ACUTE}, {0xf4, 'o', MARK_HAT},   {0xf5, 'o', MARK_TILDE}, {0xfa, 'u', MARK_ACUTE},
};

#define COUNT(a) ((int)(sizeof(a) / sizeof((a)[0])))
#define ATLAS (COUNT(glyphs) + COUNT(accents) + 1) // the last one stays blank: space

static struct {
    SDL_Texture *atlas;
    bool visible;
    char stats[512];
    char toast[256];
    uint64_t toast_until;
    enum notice notice;
} o;

static const struct glyph *find_glyph(uint32_t code) {
    for (int i = 0; i < COUNT(glyphs); i++)
        if (glyphs[i].code == code)
            return &glyphs[i];
    return NULL;
}

// Index in the atlas, or -1.
static int cell(uint32_t code) {
    if (code == ' ')
        return ATLAS - 1;
    const struct glyph *g = find_glyph(code);
    if (g)
        return (int)(g - glyphs);
    for (int i = 0; i < COUNT(accents); i++)
        if (accents[i].code == code)
            return COUNT(glyphs) + i;
    return -1;
}

static void paint(uint32_t *pixels, int stride, int index, const struct glyph *g) {
    for (int y = 0; y < 9 && g->rows[y]; y++)
        for (int x = 0; x < GLYPH_W; x++)
            if (g->rows[y][x] == '#')
                pixels[(y + 2) * stride + index * (GLYPH_W + 1) + x] = 0xffffffffu;
}

void overlay_init(SDL_Renderer *renderer) {
    o.visible = env_is_one("STREAM_OVERLAY");
    int width = ATLAS * (GLYPH_W + 1);
    uint32_t *pixels = SDL_calloc((size_t)width * GLYPH_H, 4);
    if (!pixels)
        return;
    for (int i = 0; i < COUNT(glyphs); i++)
        paint(pixels, width, i, &glyphs[i]);
    static const char *marks[][2] = {
        {".....", "....."}, {"...#.", "..#.."}, {".#...", "..#.."}, {"..#..", ".#.#."}, {".##.#", "#..#."},
    };
    for (int i = 0; i < COUNT(accents); i++) {
        int index = COUNT(glyphs) + i;
        const struct accented *a = &accents[i];
        paint(pixels, width, index, find_glyph(a->base == 'i' ? 0x0131 : (uint32_t)a->base));
        int at = index * (GLYPH_W + 1);
        if (a->mark == MARK_CEDILLA) {
            pixels[9 * width + at + 2] = 0xffffffffu;
            pixels[10 * width + at + 1] = 0xffffffffu;
            continue;
        }
        // Capitals use the two rows above; small letters have room one row lower.
        int top = a->base >= 'a' ? 1 : 0;
        for (int y = 0; y < 2; y++)
            for (int x = 0; x < GLYPH_W; x++)
                if (marks[a->mark][y][x] == '#')
                    pixels[(top + y) * width + at + x] = 0xffffffffu;
    }
    o.atlas = SDL_CreateTexture(renderer, SDL_PIXELFORMAT_RGBA32, SDL_TEXTUREACCESS_STATIC, width, GLYPH_H);
    if (o.atlas) {
        SDL_UpdateTexture(o.atlas, NULL, pixels, width * 4);
        SDL_SetTextureBlendMode(o.atlas, SDL_BLENDMODE_BLEND);
        SDL_SetTextureScaleMode(o.atlas, SDL_SCALEMODE_NEAREST);
    }
    SDL_free(pixels);
}

void overlay_quit(void) {
    SDL_DestroyTexture(o.atlas);
    o.atlas = NULL;
}

void overlay_toggle(void) {
    o.visible = !o.visible;
    render_dirty();
}
bool overlay_visible(void) {
    return o.visible;
}
void overlay_stats(const char *text) {
    SDL_strlcpy(o.stats, text, sizeof(o.stats));
    if (o.visible)
        render_dirty();
}
void overlay_toast(const char *text, unsigned duration_ms) {
    SDL_strlcpy(o.toast, text, sizeof(o.toast));
    o.toast_until = duration_ms ? now_ms() + duration_ms : 0;
    render_dirty();
}
void overlay_toast_clear(void) {
    if (o.toast[0])
        render_dirty();
    o.toast[0] = 0;
    o.toast_until = 0;
}
void overlay_notice(enum notice notice) {
    if (o.notice != notice)
        render_dirty();
    o.notice = notice;
}
enum notice overlay_current_notice(void) {
    return o.notice;
}
uint64_t overlay_deadline(void) {
    return o.toast_until;
}
void overlay_tick(uint64_t now) {
    if (o.toast_until && now >= o.toast_until)
        overlay_toast_clear();
}

int overlay_glyph_missing(const char *text) {
    uint32_t code;
    while ((code = SDL_StepUTF8(&text, NULL)))
        if (code != '\n' && cell(code) < 0)
            return (int)code;
    return 0;
}

static void text_size(const char *text, int *columns, int *lines) {
    int column = 0;
    *columns = 0;
    *lines = 1;
    uint32_t code;
    while ((code = SDL_StepUTF8(&text, NULL))) {
        if (code == '\n') {
            (*lines)++;
            column = 0;
        } else if (++column > *columns) {
            *columns = column;
        }
    }
}

static void draw_text(SDL_Renderer *renderer, const char *text, float x, float y, float scale) {
    float left = x;
    uint32_t code;
    while ((code = SDL_StepUTF8(&text, NULL))) {
        if (code == '\n') {
            x = left;
            y += (GLYPH_H + 2) * scale;
            continue;
        }
        int index = cell(code);
        SDL_FRect from = {(float)(index < 0 ? cell('?') : index) * (GLYPH_W + 1), 0, GLYPH_W, GLYPH_H};
        SDL_FRect to = {x, y, GLYPH_W * scale, GLYPH_H * scale};
        SDL_RenderTexture(renderer, o.atlas, &from, &to);
        x += (GLYPH_W + 1) * scale;
    }
}

// A dark box with text. anchor: 0 top left, 1 top center, 2 middle.
static void box(SDL_Renderer *renderer, const char *text, int anchor, int width, int height, float scale) {
    int columns, lines;
    text_size(text, &columns, &lines);
    float pad = 6 * scale;
    // Long lines shrink rather than leave the window.
    float fit = (width - 24) / ((columns * (GLYPH_W + 1) + 12.0f));
    if (fit < scale)
        scale = SDL_max(1.0f, SDL_floorf(fit));
    float w = columns * (GLYPH_W + 1) * scale + 2 * pad;
    float h = lines * (GLYPH_H + 2) * scale + 2 * pad;
    SDL_FRect area = {anchor ? SDL_floorf((width - w) / 2) : 12,
                      anchor == 2 ? SDL_floorf((height - h) / 2) : anchor == 1 ? 14 : 12, w, h};
    SDL_SetRenderDrawBlendMode(renderer, SDL_BLENDMODE_BLEND);
    SDL_SetRenderDrawColor(renderer, 11, 15, 23, 215);
    SDL_RenderFillRect(renderer, &area);
    draw_text(renderer, text, area.x + pad, area.y + pad + scale, scale);
}

void overlay_draw(SDL_Renderer *renderer, int width, int height) {
    if (!o.atlas)
        return;
    float scale = height >= 1400 ? 3 : height >= 480 ? 2 : 1;
    if (o.visible && o.stats[0])
        box(renderer, o.stats, 0, width, height, scale);
    if (o.toast[0])
        box(renderer, o.toast, 1, width, height, scale);
    if (o.notice == NOTICE_LINK)
        box(renderer, "Reconectando…\nA rede caiu. A última imagem fica na tela.\nCtrl+Alt+Shift+Q para sair.", 2,
            width, height, scale);
    else if (o.notice == NOTICE_CAPTURE)
        box(renderer,
            "O computador está sem captura de tela\nEle pode estar bloqueado ou pedindo autorização.\n"
            "Ctrl+Alt+Shift+Q para sair.",
            2, width, height, scale);
}
