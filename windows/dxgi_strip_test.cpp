#include "dxgi_strip.h"
#include <cassert>

int main() {
    constexpr unsigned width=350, pitch=width*4+32;
    constexpr unsigned bars[]={0xffffff,0xffff00,0x00ffff,0x00ff00,0xff00ff,0xff0000,0x0000ff};
    std::vector<unsigned char> bytes(pitch*m2::rows,0x41);
    for(unsigned y=0;y<m2::rows;++y)
        for(unsigned x=0;x<width;++x)
            for(unsigned k=0;k<3;++k)
                bytes[pitch*y+4*x+k]=bars[x/50]>>(8*k);
    auto rgb=m2::rgb(bytes.data(),pitch,width);
    assert(rgb.size()==width*3*m2::rows);
    for(unsigned y=0;y<m2::rows;++y)
        for(unsigned x=0;x<width;++x)
            for(unsigned k=0;k<3;++k)
                assert(rgb[(y*width+x)*3+k]==((bars[x/50]>>(16-8*k))&255));
    assert(m2::rgb(bytes.data(),width*4-1,width).empty());
    for(unsigned y=10;y<36;++y)
        std::fill_n(bytes.data()+y*pitch+20*4,24*4,0);
    assert(!m2::rgb(bytes.data(),pitch,width).empty());
    std::fill_n(bytes.data()+11*pitch+160*4,4,0);
    assert(m2::rgb(bytes.data(),pitch,width).empty());
    std::fill(bytes.begin(),bytes.end(),0);
    assert(m2::rgb(bytes.data(),pitch,width).empty());
}
