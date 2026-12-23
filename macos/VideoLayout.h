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

// Part of a full screen view that the camera housing does not cover. A video with the shape of the
// whole panel keeps all of it: that is the native resolution, chosen with the housing in mind.
static inline CGRect clearOfNotch(CGRect bounds, CGSize video, CGFloat inset, bool topAtMaxY) {
    if (inset<=0 || inset>=bounds.size.height || video.width<=0 || video.height<=0) return bounds;
    if (fabs(video.width/video.height-bounds.size.width/bounds.size.height)<0.005) return bounds;
    if (!topAtMaxY) bounds.origin.y+=inset;
    bounds.size.height-=inset;
    return bounds;
}

// topInset is a share of the texture height. CoreImage puts y=0 in the first texture row, which is
// the top of the screen, so the image is flipped to stay upright.
static inline void renderVideo(CIContext *context, CIImage *source, id<MTLTexture> texture,
                               id<MTLCommandBuffer> commands, CGColorSpaceRef space, CGFloat topInset=0) {
    CGRect bounds=CGRectMake(0,0,texture.width,texture.height);
    CGRect target=videoRect(clearOfNotch(bounds,source.extent.size,topInset*texture.height,false),source.extent.size);
    CGFloat scale=target.size.width/source.extent.size.width;
    CGAffineTransform transform=CGAffineTransformMake(scale,0,0,-scale,
        target.origin.x-source.extent.origin.x*scale,CGRectGetMaxY(target)+source.extent.origin.y*scale);
    CIImage *center=[source imageByApplyingTransform:transform];
    CIImage *black=[CIImage imageWithColor:[CIColor colorWithRed:0 green:0 blue:0]];
    [context render:[center imageByCompositingOverImage:black] toMTLTexture:texture
      commandBuffer:commands bounds:bounds colorSpace:space];
}
