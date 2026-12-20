#pragma once
#include <algorithm>
#include <cstdlib>
#include <vector>

// Only the lab DLL includes this helper. Validate all seven bars before writing.
namespace m2 {
constexpr unsigned rows = 64;
inline std::vector<unsigned char> rgb(const unsigned char* data, unsigned pitch, unsigned width) {
    if (!data || width < 140 || width > 16384 || pitch < width*4) return {};
    constexpr int bars[7][3] = {{255,255,255},{255,255,0},{0,255,255},{0,255,0},
                                {255,0,255},{255,0,0},{0,0,255}};
    std::vector<unsigned char> result(width*rows*3);
    unsigned left=width, right=0, top=rows, bottom=0;
    for(unsigned y=0; y<rows; ++y) {
        for(unsigned x=0; x<width; ++x) {
            const auto* bgra=data+pitch*y+4*x;
            auto* out=result.data()+3*(width*y+x);
            unsigned bar=x*7/width;
            for(unsigned k=0; k<3; ++k) {
                out[k]=bgra[2-k];
                // Ignore chroma bleed at the six boundaries. Allow one cursor-sized region.
                if ((bar && x<=width*bar/7+5) || (bar<6 && x+5>=width*(bar+1)/7)) continue;
                if (std::abs(int(out[k])-bars[bar][k])>32) {
                    left=std::min(left,x); right=std::max(right,x);
                    top=std::min(top,y); bottom=std::max(bottom,y);
                    if (right-left>=48 || bottom-top>=48) return {};
                }
            }
        }
    }
    return result;
}
}
