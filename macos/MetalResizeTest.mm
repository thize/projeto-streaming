#define STREAM_METAL_TEST 1
#include "MetalPlayer.mm"
#include <cassert>

static std::atomic_uint released{0};
static void recycle(void *,const void *bytes){
    free((void*)bytes);
    ++released;
}
static CVPixelBufferRef white(){
    CVPixelBufferRef pixel=nullptr;
    void *bytes=malloc(64*32*4);
    memset(bytes,255,64*32*4);
    assert(CVPixelBufferCreateWithBytes(nullptr,64,32,kCVPixelFormatType_32BGRA,
        bytes,64*4,recycle,nullptr,nullptr,&pixel)==kCVReturnSuccess);
    return pixel;
}
static void draw(Renderer *renderer,unsigned w,unsigned h){
    auto descriptor=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
        width:w height:h mipmapped:NO];
    descriptor.storageMode=MTLStorageModeShared;
    descriptor.usage=MTLTextureUsageShaderRead|MTLTextureUsageShaderWrite|MTLTextureUsageRenderTarget;
    id<MTLTexture> target=[renderer.queue.device newTextureWithDescriptor:descriptor];
    assert(target);
    [renderer drawVideo:nil offscreen:target];
    for(int i=0;i<5000&&(completed!=submitted||redrawn!=redraws);++i)usleep(1000);
    assert(!gpuErrors&&completed==submitted&&redrawn==redraws);
    auto sample=[&](unsigned y){
        unsigned char pixel[4]={};
        [target getBytes:pixel bytesPerRow:4 fromRegion:MTLRegionMake2D(w/2,y,1,1) mipmapLevel:0];
        assert(pixel[3]==255);
        return pixel[0];
    };
    assert(sample(h/2)>240);
    if(h>w/2)assert(sample(2)<10);
    else assert(sample(2)>240);
}
int main(){
    @autoreleasepool{
        id<MTLDevice> gpu=MTLCreateSystemDefaultDevice();
        Renderer *renderer=[Renderer new];
        MTKView *view=[[MTKView alloc] initWithFrame:NSMakeRect(0,0,128,64) device:gpu];
        view.paused=YES;
        renderer.queue=[gpu newCommandQueue];
        renderer.context=[CIContext contextWithMTLDevice:gpu options:@{kCIContextCacheIntermediates:@NO}];
        for(int i=0;i<100;++i)assert(enqueueFrame(white()));
        assert(released==98&&replaced==98);
        priorAt=0;
        draw(renderer,128,64);
        assert(released==99&&submitted==1);
        for(CGSize size : {CGSizeMake(256,128),CGSizeMake(128,256),CGSizeMake(128,128)}){
            [renderer mtkView:view drawableSizeWillChange:size];
            [renderer drawVideo:nil offscreen:nil];
            assert(renderer.needsRedraw);
            draw(renderer,size.width,size.height);
            assert(!renderer.needsRedraw);
        }
        assert(redrawn==3&&submitted==1&&!unavailable);
        assert(enqueueFrame(white()));
        [renderer drawVideo:nil offscreen:nil];
        assert(unavailable==1);
        assert(enqueueFrame(white())&&enqueueFrame(white()));
        closeFrames();
        assert(!enqueueFrame(white())&&!latest&&!prior);
        assert(decoded==replaced+submitted+unavailable);
        renderer.lastImage=nil;
        [renderer.context clearCaches];
    }
    assert(released==104);
    puts("OK Metal 3 idle resizes, unavailable drawable retry, 104/104 buffers released");
}
