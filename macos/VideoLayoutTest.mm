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
        // Camera housing: 2880x1864 panel with 64 rows covered, in pixels and in points.
        CGRect panel=CGRectMake(0,0,2880,1864);
        CGRect clear=clearOfNotch(panel,CGSizeMake(2880,1800),64,false);
        assert(CGRectEqualToRect(videoRect(clear,CGSizeMake(2880,1800)),CGRectMake(0,64,2880,1800)));
        assert(CGRectEqualToRect(clearOfNotch(CGRectMake(0,0,1440,932),CGSizeMake(2880,1800),32,true),
                                 CGRectMake(0,0,1440,900)));
        // The native resolution uses the whole panel. So does any screen without a housing.
        assert(CGRectEqualToRect(clearOfNotch(panel,CGSizeMake(2880,1864),64,false),panel));
        assert(CGRectEqualToRect(clearOfNotch(panel,CGSizeMake(1440,932),64,false),panel));
        assert(CGRectEqualToRect(clearOfNotch(panel,CGSizeMake(2880,1800),0,false),panel));
        {
            // The CoreImage fallback leaves the same rows free and keeps the image upright:
            // red on top, darker at the bottom.
            auto dark=[CIImage imageWithColor:[CIColor colorWithRed:.5 green:0 blue:0]];
            auto source=[[red imageByCroppingToRect:CGRectMake(0,40,160,40)]
                imageByCompositingOverImage:[dark imageByCroppingToRect:CGRectMake(0,0,160,80)]];
            auto desc=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                width:160 height:100 mipmapped:NO];
            desc.storageMode=MTLStorageModeShared;
            desc.usage=MTLTextureUsageShaderRead|MTLTextureUsageShaderWrite|MTLTextureUsageRenderTarget;
            auto texture=[gpu newTextureWithDescriptor:desc];
            auto commands=[queue commandBuffer];
            renderVideo(context,source,texture,commands,space,.2);
            [commands commit];
            [commands waitUntilCompleted];
            unsigned char row[160*4];
            auto level=[&](unsigned y){
                [texture getBytes:row bytesPerRow:sizeof row fromRegion:MTLRegionMake2D(0,y,160,1) mipmapLevel:0];
                return row[80*4];
            };
            assert(level(2)<10&&level(17)<10&&level(22)>245&&level(57)>245&&level(62)<200&&level(97)>90);
        }
        CGColorSpaceRelease(space);
        // First place of the window: whole, in the middle and without black bars.
        const CGRect screens[]={CGRectMake(0,117,1710,956),CGRectMake(0,0,2560,1415),CGRectMake(-3440,25,3440,1415)};
        for(CGRect free : screens)for(CGSize video : {CGSizeMake(2880,1808),CGSizeMake(16,9)}){
            const CGRect frame=firstFrame(free,video,32);
            const CGFloat w=frame.size.width, h=frame.size.height-32;
            assert(CGRectContainsRect(free,frame)&&fabs(w/h/(video.width/video.height)-1)<0.002);
            assert(fabs(CGRectGetMidX(frame)-CGRectGetMidX(free))<=0.5&&fabs(CGRectGetMidY(frame)-CGRectGetMidY(free))<=0.5);
            assert(w<=free.size.width*0.8+1&&h<=free.size.height*0.8+1);
            assert(fabs(w-free.size.width*0.8)<=1||fabs(h-free.size.height*0.8)<=1);
        }
        assert(CGRectEqualToRect(firstFrame(screens[0],CGSizeMake(2880,1808),32),CGRectMake(246,197,1218,797)));
        assert(CGRectEqualToRect(firstFrame(screens[1],CGSizeMake(16,9),32),CGRectMake(274,126,2012,1164)));
        assert(CGSizeEqualToSize(firstFrame(CGRectMake(0,0,700,450),CGSizeMake(16,9),32).size,CGSizeMake(640,392)));
        assert(CGSizeEqualToSize(firstFrame(CGRectMake(0,0,500,900),CGSizeMake(16,9),32).size,CGSizeMake(500,313)));
        // Another shape of video: same area and same top left corner.
        const CGRect old=CGRectMake(100,200,960,572), fit=reshapedFrame(old,CGSizeMake(2880,1808),32,screens[0]);
        assert(fit.origin.x==100&&CGRectGetMaxY(fit)==772&&fit.size.width==909&&fit.size.height==603);
        assert(fabs(fit.size.width*(fit.size.height-32)/(960*540.0)-1)<0.002);
        assert(CGRectEqualToRect(reshapedFrame(fit,CGSizeMake(2880,1808),32,screens[0]),fit));
        assert(CGRectEqualToRect(reshapedFrame(CGRectMake(100,200,960,574),CGSizeMake(16,9),32,screens[0]),CGRectMake(100,200,960,574)));
        assert(CGRectEqualToRect(reshapedFrame(old,CGSizeMake(21,9),32,CGRectMake(0,0,1100,900)),CGRectMake(0,772-503,1100,503)));
        // At the edge of the screen it comes back in, and it is never larger than the free part.
        const CGRect edge=reshapedFrame(CGRectMake(1200,117,510,832),CGSizeMake(16,9),32,screens[0]);
        assert(CGRectGetMaxX(edge)==1710&&CGRectGetMaxY(edge)==949&&edge.size.width==852);
        const CGRect most=reshapedFrame(CGRectMake(0,117,1710,956),CGSizeMake(9,16),32,screens[0]);
        assert(CGRectEqualToRect(most,CGRectMake(0,117,520,956)));

        // The standard pointer is as big as the Mac's at any scale of Windows and in any window.
        auto pointer=[](double w,double h,double scale,double video){
            return hostPointerSize(CGSizeMake(w,h),scale,CGSizeMake(video,video));
        };
        for(double scale : {1.0,1.25,1.5,2.0})for(double video : {0.2,0.6}){
            const CGSize size=pointer(32*scale,32*scale,scale,video);
            assert(fabs(size.width-28.8)<0.01&&fabs(size.height-28.8)<0.01);
        }
        assert(fabs(pointer(32,32,2,0.6).width-14.4)<0.01&&fabs(pointer(35,20,1,0.6).height-18)<0.01);
        assert(fabs(pointer(16,16,1,0.6).width-14.4)<0.01&&fabs(pointer(8,4,1,0.6).height-6)<0.01);
        // A big one covers a part of the screen there: it follows the video, from 12 to 128 points.
        assert(fabs(pointer(48,48,1,0.5).width-24)<0.01&&fabs(pointer(128,64,1,0.5).height-32)<0.01);
        assert(fabs(pointer(36,36,1,0.2).width-12)<0.01&&fabs(pointer(256,128,1,0.9).height-64)<0.01);
        printf("Metal verified %d layouts at 1x and 2x\n",count);
    }
}
