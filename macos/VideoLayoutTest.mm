#import <Cocoa/Cocoa.h>
#include "VideoLayout.h"
#include <cassert>
#include <vector>

int main() {
    @autoreleasepool {
        auto gpu=MTLCreateSystemDefaultDevice();
        assert(gpu);
        auto queue=[gpu newCommandQueue];
        auto context=[CIContext contextWithMTLDevice:gpu options:@{kCIContextCacheIntermediates:@NO}];
        auto space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        auto red=[CIImage imageWithColor:[CIColor colorWithRed:1 green:0 blue:0]];
        assert(CGRectIsEmpty(videoRect(CGRectZero,CGSizeMake(16,9))));
        int count=0;
        for(auto video : {CGSizeMake(160,90),CGSizeMake(90,160),CGSizeMake(210,90)}) {
            auto source=[red imageByCroppingToRect:CGRectMake(17,19,video.width,video.height)];
            for(auto size : {CGSizeMake(320,180),CGSizeMake(240,240),CGSizeMake(180,320)}) {
                CGRect points=videoRect(CGRectMake(0,0,size.width,size.height),video);
                assert(fabs(CGRectGetMidX(points)-size.width/2)<0.01);
                assert(fabs(CGRectGetMidY(points)-size.height/2)<0.01);
                assert(fabs(points.size.width/points.size.height-video.width/video.height)<0.001);
                assert(fabs(points.size.width-size.width)<0.01||fabs(points.size.height-size.height)<0.01);
                for(int scale : {1,2}) @autoreleasepool {
                    unsigned w=size.width*scale, h=size.height*scale;
                    auto desc=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                        width:w height:h mipmapped:NO];
                    desc.storageMode=MTLStorageModeShared;
                    desc.usage=MTLTextureUsageShaderRead|MTLTextureUsageShaderWrite|MTLTextureUsageRenderTarget;
                    auto texture=[gpu newTextureWithDescriptor:desc];
                    auto commands=[queue commandBuffer];
                    renderVideo(context,source,texture,commands,space);
                    [commands commit];
                    [commands waitUntilCompleted];
                    assert(commands.status==MTLCommandBufferStatusCompleted);
                    std::vector<unsigned char> data(w*h*4);
                    [texture getBytes:data.data() bytesPerRow:w*4 fromRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0];
                    // Skip only the interpolated edge of the image.
                    for(unsigned y=0;y<h;y+=3)for(unsigned x=0;x<w;x+=3){
                        CGPoint p=CGPointMake((x+0.5)/scale,(y+0.5)/scale);
                        bool inside=CGRectContainsPoint(CGRectInset(points,4,4),p);
                        if(!inside&&CGRectContainsPoint(CGRectInset(points,-4,-4),p))continue;
                        auto pixel=&data[(y*w+x)*4];
                        assert((inside?pixel[0]>245:pixel[0]<10)&&pixel[1]<10&&pixel[2]<10&&pixel[3]==255);
                    }
                    ++count;
                }
            }
        }
        CGColorSpaceRelease(space);
        printf("Metal verified %d layouts at 1x and 2x\n",count);
    }
}
