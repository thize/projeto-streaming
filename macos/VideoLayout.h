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

// Window with an image of this width and shape under its title bar, no larger than the free part of
// the screen.
static inline CGSize framedSize(CGFloat width, CGFloat ratio, CGFloat title, CGSize free) {
    width=round(MIN(width,MIN(free.width,(free.height-title)*ratio)));
    return CGSizeMake(width,MIN(round(width/ratio)+title,free.height));
}

// First place of the player window: image and title bar in the middle of the free part of the screen,
// taking 80% of its sides at most.
static inline CGRect firstFrame(CGRect visible, CGSize video, CGFloat title) {
    const CGFloat ratio=video.width/video.height;
    const CGFloat width=0.8*MIN(visible.size.width,visible.size.height*ratio);
    const CGSize size=framedSize(MAX(width,MAX(640,360*ratio)),ratio,title,visible.size);
    return CGRectMake(round(CGRectGetMidX(visible)-size.width/2),round(CGRectGetMidY(visible)-size.height/2),
                      size.width,size.height);
}

// The same area in the shape of the video, from the same top left corner. The corner only gives way
// to stay in the free part of the screen.
static inline CGRect reshapedFrame(CGRect frame, CGSize video, CGFloat title, CGRect visible) {
    const CGFloat ratio=video.width/video.height, height=frame.size.height-title;
    if (height<=0 || fabs(frame.size.width/height/ratio-1)<=0.005) return frame;
    const CGSize size=framedSize(sqrt(frame.size.width*height*ratio),ratio,title,visible.size);
    const CGFloat x=MAX(CGRectGetMinX(visible),MIN(CGRectGetMinX(frame),CGRectGetMaxX(visible)-size.width));
    const CGFloat top=MIN(CGRectGetMaxY(visible),MAX(CGRectGetMaxY(frame),CGRectGetMinY(visible)+size.height));
    return CGRectMake(x,top-size.height,size.width,size.height);
}

// Size in points of the pointer drawn by the other computer. A standard one is as big as the Mac's in
// any window. A larger one, like the brush of a drawing program, covers a part of that screen and
// follows the video.
static inline CGSize hostPointerSize(CGSize pixels, double scale, CGSize videoScale) {
    CGSize size=MAX(pixels.width,pixels.height)<=32*scale*1.1
        ? CGSizeMake(pixels.width/scale*0.9,pixels.height/scale*0.9)
        : CGSizeMake(pixels.width*videoScale.width,pixels.height*videoScale.height);
    const CGFloat side=MAX(size.width,size.height), k=side<=0?1:MIN(128,MAX(12,side))/side;
    return CGSizeMake(size.width*k,size.height*k);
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
