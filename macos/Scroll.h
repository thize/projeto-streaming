#pragma once
#include <initializer_list>
#include <math.h>
#include <stdint.h>

// How the scrolling of this Mac becomes the wheel of the other computer. No window, no clock.
struct ScrollPlace {
    double hostWidth=0;                  // pixels of the screen there
    double imageWidth=0,imageHeight=0;   // points of the image here
    double scale=1,lines=3,chars=3;      // of the screen and of each notch there
    bool pages=false;                    // a notch there turns a whole page
};
// Wheel units for each point, so the content moves what the fingers moved.
struct WheelRate { double vertical=1.2,horizontal=1.2; };
static inline WheelRate wheelRate(const ScrollPlace &p) {
    // Browsers and current programs move 100 logical pixels for a notch (120) of three lines.
    const double pixels=p.hostWidth>0&&p.imageWidth>0?p.hostWidth/p.imageWidth:1;
    const double base=1.2*pixels/p.scale*3;
    return {p.pages&&p.imageHeight>0?120/p.imageHeight:base/p.lines,base/p.chars};
}
// An older host does not tell its scale, but Windows draws the pointer in it.
static inline double scaleFromPointer(unsigned width,unsigned height) {
    if (width!=height) return 1;
    for (unsigned side : {32u,40u,48u,56u,64u,80u,96u}) if (width==side) return side/32.0;
    return 1;
}

// Wheel units waiting to go, the vertical axis first.
struct WheelDebt {
    static constexpr double kLinePoints=40,kNotchPoints=40;
    double owed[2]={};
    double walked[2]={};   // points on the way to the next notch of a game
    bool game=false;
    void clear() { for (int i=0;i<2;i++) owed[i]=walked[i]=0; }
    void begin() { for (int i=0;i<2;i++) { owed[i]=trunc(owed[i]); walked[i]=0; } }
    // A game counts whole notches, and there is no distance to follow.
    void play(bool on) { if (on!=game) clear(); game=on; }
    void add(int axis,double units) {
        // Turning back leaves nothing of the other way behind.
        if (owed[axis]*units<0) owed[axis]=trunc(owed[axis]);
        owed[axis]+=units;
    }
    // A common wheel, in lines. A slow notch comes as a tenth of a line and a fast one as several.
    void notches(int axis,double lines,double rate) {
        if (lines==0) return;
        const double count=game?1:fmax(1,round(fabs(lines)*kLinePoints*rate/120));
        add(axis,copysign(count*120,lines));
    }
    // A trackpad or a Magic Mouse, in points.
    void glide(int axis,double points,double rate,bool momentum) {
        if (!game) { add(axis,points*rate); return; }
        if (momentum||points==0) return;
        if (walked[axis]*points<0) walked[axis]=0;
        walked[axis]+=points;
        if (fabs(walked[axis])<kNotchPoints) return;
        add(axis,copysign(120,points));
        // The rest of a fast movement is not played later.
        walked[axis]=fmod(walked[axis],kNotchPoints);
    }
    // The next packet. The host takes at most 2400 on each axis.
    bool take(int16_t *out) {
        for (int i=0;i<2;i++) {
            const double step=fmax(-2400,fmin(2400,trunc(owed[i])));
            owed[i]-=step;
            out[i]=int16_t(step);
        }
        return out[0]||out[1];
    }
};

// Coast is the momentum after the fingers left, and Rest its end. A turn of a common wheel is Loose.
enum class GestureStep { Loose, Begin, Move, End, Coast, Rest };
// A gesture belongs to what was under the pointer when it began, its momentum included. A loose turn
// is asked every time. A stuck pointer has nowhere else to be.
struct GestureOwner {
    bool ours=false,lifted=false;
    template<class Over> bool takes(GestureStep step,bool stuck,Over over) {
        if (step==GestureStep::Loose) return stuck||over();
        const bool momentum=step==GestureStep::Coast||step==GestureStep::Rest;
        if (stuck||step==GestureStep::Begin) ours=stuck||over();
        else if (lifted&&!momentum) ours=false; // this one began where nobody told us
        const bool mine=ours;
        if (!momentum) lifted=step==GestureStep::End;
        if (step==GestureStep::Rest) ours=false;
        return mine;
    }
};

// Three fingers to the side: the button of the mouse that goes back or forward.
static inline unsigned swipeButton(double deltaX) { return deltaX>.5?8:deltaX<-.5?16:0; }
