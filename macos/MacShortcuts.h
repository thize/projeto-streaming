// The keys held on this Mac and what each of them left pressed on the other computer, with the
// text gestures of the Mac turned into those of Windows. No system calls: a key comes in and the
// codes to send come out, in order.
#pragma once
#include <cstdint>
#include <vector>

struct KeyStroke { uint8_t code; bool down; };

struct MacShortcuts {
    using Strokes = std::vector<KeyStroke>;
    // What the other computer has in place of the Option or Command held here.
    enum class Trade : uint8_t {
        None,   // their own codes
        Word,   // the right Control for Option
        Line,   // nothing for Command
        Switch, // Alt for Command, while it picks a window
        Loose,  // nothing for both: a game or the mouse took over, and the next key brings them back
    };
    // The right Control: in a layout with AltGr, letting go of the right Alt lets go of the left one.
    static constexpr uint8_t kControl = 0x9d, kAlt = 0x38, kHome = 0xc7, kEnd = 0xcf;
    // F24, which nothing uses. Control going down and up with no key between is a gesture of Windows:
    // it finds the pointer, and with Shift it changes the keyboard layout.
    static constexpr uint8_t kNeutral = 0x76;

    // `k` is 54...62. `on` says whether the gestures are in use right now.
    Strokes modifier(unsigned k, uint8_t scan, bool down, bool fromTap, bool on) {
        Strokes out;
        if (!on) stop(out);
        const unsigned i = k - 54;
        if (held[i] == down) {
            // Command may have been down since before a reset, unlike the keys pressed with it.
            if (on && !down && !fromTap && isCommand(i)) releaseChords(out);
            return out;
        }
        if (down) {
            const bool covered = trade != Trade::Loose && stands(i, trade);
            // Shift extends the selection, so it never undoes a trade.
            if (!covered && !isShift(i)) enter(Trade::None, out);
            held[i] = true;
            own[i] = scan;
            shown[i] = !covered;
            if (shown[i]) out.push_back({scan, true});
            return out;
        }
        held[i] = false;
        if (!fromTap && isCommand(i)) releaseChords(out);
        if (shown[i]) out.push_back({own[i], false});
        shown[i] = false;
        for (unsigned j = 0; j < 9; j++) if (held[j] && stands(j, trade)) return out;
        enter(Trade::None, out);
        return out;
    }

    Strokes key(unsigned k, uint8_t scan, bool down, bool repeat, bool command, bool fromTap, bool on) {
        Strokes out;
        if (!on) stop(out);
        // Do not revive keys held through a focus loss or pause.
        if ((!down || repeat) && !sent[k]) return out;
        if (!fromTap) {
            if (down && command) chord[k] = true;
            else if (!down) chord[k] = false;
        }
        if (!down) {
            release(k, out);
            return out;
        }
        Gesture next = on ? gesture(k, scan) : Gesture{scan, Trade::None};
        if (repeat) {
            // The first Esc closed the list. Another one with Alt would send the window to the back.
            if (k == kEsc && trade == Trade::Switch) return out;
            if (next.code != sent[k]) next = {sent[k], Trade::None};
        } else {
            if (sent[k] != next.code) release(k, out);
            listOpen = k != kEsc;
        }
        sent[k] = next.code;
        traded[k] = next.code != scan;
        // Main and keypad equals share a Set 1 code. A gesture goes out anyway: the key that has its
        // code may be one whose KeyUp never came. A key that stays silent undoes no trade either:
        // Alt would come back with nothing after it, and open the menu.
        if (!traded[k])
            for (unsigned i = 0; i < 128; i++)
                if (i != k && sent[i] == scan && !traded[i]) return out;
        enter(next.trade, out);
        out.push_back({next.code, true});
        return out;
    }

    // Before a click or a turn of the wheel, which are not part of a text gesture: the other computer
    // would take them with Control, or without the Command held here. Alt keeps picking a window.
    Strokes pointer() {
        Strokes out;
        if (trade == Trade::Word) enter(Trade::Loose, out);
        else if (trade == Trade::Line) enter(Trade::None, out);
        return out;
    }

    // The gestures are no longer in use. Lets go of what they hold, and keeps the other keys.
    void stop(Strokes &out) {
        for (unsigned k = 0; k < 128; k++) {
            if (!traded[k]) continue;
            chord[k] = false;
            release(k, out);
        }
        if (trade != Trade::None) enter(Trade::Loose, out);
    }

    // Whether the modifiers held here keep this code of theirs pressed there.
    bool holds(uint8_t code) const {
        if (trade == Trade::Word && code == kControl) return true;
        for (unsigned i = 0; i < 9; i++) if (shown[i] && own[i] == code) return true;
        return false;
    }

private:
    struct Gesture { uint8_t code; Trade trade; };
    static constexpr unsigned kDelete = 51, kEsc = 53, kTab = 48, kForwardDelete = 117,
                              kLeft = 123, kRight = 124, kDown = 125, kUp = 126;
    uint8_t sent[128] = {};  // code each key left pressed, 0 when it is up
    bool traded[128] = {};   // that code is not the key's own
    bool chord[128] = {};    // pressed with Command
    bool held[9] = {};       // modifiers held here, from key 54
    bool shown[9] = {};      // those whose own code is pressed there
    uint8_t own[9] = {};
    Trade trade = Trade::None;
    bool listOpen = false;

    static bool isCommand(unsigned i) { return i == 0 || i == 1; }
    static bool isShift(unsigned i) { return i == 2 || i == 6; }
    static bool isOption(unsigned i) { return i == 4 || i == 7; }
    // The trade puts something else in place of this modifier.
    static bool stands(unsigned i, Trade t) {
        if (isOption(i)) return t == Trade::Word || t == Trade::Loose;
        return isCommand(i) && (t == Trade::Line || t == Trade::Switch || t == Trade::Loose);
    }
    Gesture gesture(unsigned k, uint8_t scan) const {
        const bool command = held[0] || held[1], option = held[4] || held[7], control = held[5] || held[8];
        const bool arrow = k >= kLeft && k <= kUp;
        if (control || command == option) return {scan, Trade::None};
        if (option) return {scan, arrow || k == kDelete || k == kForwardDelete ? Trade::Word : Trade::None};
        if (k == kTab || (trade == Trade::Switch && listOpen && (arrow || k == kEsc))) return {scan, Trade::Switch};
        switch (k) {
            case kLeft: return {kHome, Trade::Line};
            case kRight: return {kEnd, Trade::Line};
            case kUp: return {kHome, Trade::None};
            case kDown: return {kEnd, Trade::None};
        }
        return {scan, Trade::None};
    }
    void enter(Trade next, Strokes &out) {
        if (next == trade) return;
        // The right Control always had a key after it. Only a Shift that came later makes a gesture.
        if (trade == Trade::Word ? held[2] || held[6]
                : (next == Trade::Line || next == Trade::Switch) && (shown[0] || shown[1])) {
            out.push_back({kNeutral, true});
            out.push_back({kNeutral, false});
        }
        if (trade == Trade::Word) out.push_back({kControl, false});
        if (trade == Trade::Switch) out.push_back({kAlt, false});
        // Control goes down before Alt goes up, or Windows opens the menu of the window.
        if (next == Trade::Word) out.push_back({kControl, true});
        trade = next;
        for (unsigned i = 0; i < 9; i++) {
            const bool show = held[i] && !stands(i, trade);
            if (show != shown[i]) out.push_back({own[i], show});
            shown[i] = show;
        }
        if (trade == Trade::Switch) out.push_back({kAlt, true});
    }
    // AppKit may omit KeyUp events for keys pressed while Command was held.
    void releaseChords(Strokes &out) {
        for (unsigned k = 0; k < 128; k++) {
            if (!chord[k]) continue;
            chord[k] = false;
            release(k, out);
        }
    }
    void release(unsigned k, Strokes &out) {
        const uint8_t code = sent[k];
        sent[k] = 0;
        traded[k] = false;
        if (!code) return;
        // Release only the last owner.
        for (unsigned i = 0; i < 128; i++) if (sent[i] == code) return;
        out.push_back({code, false});
    }
};
