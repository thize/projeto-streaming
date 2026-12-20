#pragma once
#import <CoreImage/CoreImage.h>
#import <Metal/Metal.h>

// The pointer uses points, the drawable uses pixels. Both fit the same source.
static inline CGRect videoRect(CGRect bounds, CGSize video) {
    if (CGRectIsEmpty(bounds) || video.width<=0 || video.height<=0) return CGRectZero;
    CGFloat scale=MIN(bounds.size.width/video.width,bounds.size.height/video.height);
    return CGRectInset(bounds,(bounds.size.width-video.width*scale)/2,
                              (bounds.size.height-video.height*scale)/2);
}

static inline void renderVideo(CIContext *context, CIImage *source, id<MTLTexture> texture,
                               id<MTLCommandBuffer> commands, CGColorSpaceRef space) {
    CGRect bounds=CGRectMake(0,0,texture.width,texture.height);
    CGRect target=videoRect(bounds,source.extent.size);
    CGFloat scale=target.size.width/source.extent.size.width;
    CGAffineTransform transform=CGAffineTransformMake(scale,0,0,scale,
        target.origin.x-source.extent.origin.x*scale,target.origin.y-source.extent.origin.y*scale);
    CIImage *center=[source imageByApplyingTransform:transform];
    CIImage *black=[CIImage imageWithColor:[CIColor colorWithRed:0 green:0 blue:0]];
    [context render:[center imageByCompositingOverImage:black] toMTLTexture:texture
      commandBuffer:commands bounds:bounds colorSpace:space];
}
