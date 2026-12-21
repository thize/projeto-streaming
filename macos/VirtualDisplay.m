#import "VirtualDisplay.h"
#import <objc/runtime.h>

// Private CoreGraphics virtual display API (present on macOS 13+).
// Runtime class lookup keeps compilation clean on every macOS SDK without private headers.
@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(NSUInteger)width height:(NSUInteger)height refreshRate:(double)refreshRate;
@end

@interface CGVirtualDisplaySettings : NSObject
@property (nonatomic, assign) unsigned int hiDPI;
@property (nonatomic, strong) NSArray<CGVirtualDisplayMode *> *modes;
@end

@interface CGVirtualDisplayDescriptor : NSObject
@property (nonatomic, strong) dispatch_queue_t queue;
@property (nonatomic, strong) NSString *name;
@property (nonatomic, assign) unsigned int maxPixelsWide;
@property (nonatomic, assign) unsigned int maxPixelsHigh;
@property (nonatomic, assign) CGSize sizeInMillimeters;
@property (nonatomic, assign) unsigned int productID;
@property (nonatomic, assign) unsigned int vendorID;
@property (nonatomic, assign) unsigned int serialNum;
@property (nonatomic, copy, nullable) void (^terminationHandler)(id, id);
@end

@interface CGVirtualDisplay : NSObject
@property (nonatomic, readonly) CGDirectDisplayID displayID;
- (nullable instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@end

@implementation StreamVirtualDisplay {
    id _display;
    CGDirectDisplayID _displayID;
}

+ (BOOL)isAvailable {
    return NSClassFromString(@"CGVirtualDisplay") != nil &&
           NSClassFromString(@"CGVirtualDisplayDescriptor") != nil &&
           NSClassFromString(@"CGVirtualDisplaySettings") != nil &&
           NSClassFromString(@"CGVirtualDisplayMode") != nil;
}

- (nullable instancetype)initWithWidth:(NSUInteger)width
                                height:(NSUInteger)height
                           refreshRate:(double)hz
                                 hiDPI:(BOOL)hiDPI
                                  name:(NSString *)name {
    self = [super init];
    if (!self) return nil;

    if (![StreamVirtualDisplay isAvailable]) {
        return nil;
    }

    NSUInteger w = MIN(MAX(width, 640UL), 5120UL) & ~1UL;
    NSUInteger h = MIN(MAX(height, 360UL), 2880UL) & ~1UL;
    double rate = (hz >= 24.0 && hz <= 240.0) ? hz : 60.0;

    Class descClass = NSClassFromString(@"CGVirtualDisplayDescriptor");
    Class settingsClass = NSClassFromString(@"CGVirtualDisplaySettings");
    Class modeClass = NSClassFromString(@"CGVirtualDisplayMode");
    Class displayClass = NSClassFromString(@"CGVirtualDisplay");

    CGVirtualDisplayDescriptor *desc = [[descClass alloc] init];
    desc.name = name.length > 0 ? name : @"Stream Virtual Display";
    desc.maxPixelsWide = (unsigned int)(hiDPI ? MIN(w * 2UL, 7680UL) : w);
    desc.maxPixelsHigh = (unsigned int)(hiDPI ? MIN(h * 2UL, 4320UL) : h);
    // Physical size around ~110 DPI preserves realistic UI scaling.
    double mmW = (double)w * 25.4 / 110.0;
    double mmH = (double)h * 25.4 / 110.0;
    desc.sizeInMillimeters = CGSizeMake(mmW, mmH);
    desc.vendorID = 0x5354;   // 'ST'
    desc.productID = 0x524D;  // 'RM'
    desc.serialNum = (unsigned int)(arc4random() & 0x7fffffffU);
    desc.queue = dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0);

    CGVirtualDisplay *display = [[displayClass alloc] initWithDescriptor:desc];
    if (!display) {
        return nil;
    }

    CGVirtualDisplaySettings *settings = [[settingsClass alloc] init];
    settings.hiDPI = hiDPI ? 1U : 0U;
    NSMutableArray *modes = [NSMutableArray array];
    CGVirtualDisplayMode *primary = [[modeClass alloc] initWithWidth:w height:h refreshRate:rate];
    if (primary) {
        [modes addObject:primary];
    }
    if (hiDPI && w / 2UL >= 640UL && h / 2UL >= 360UL) {
        CGVirtualDisplayMode *logical = [[modeClass alloc] initWithWidth:w / 2UL height:h / 2UL refreshRate:rate];
        if (logical) {
            [modes addObject:logical];
        }
    }
    if (rate != 60.0) {
        CGVirtualDisplayMode *fallback60 = [[modeClass alloc] initWithWidth:w height:h refreshRate:60.0];
        if (fallback60) {
            [modes addObject:fallback60];
        }
    }
    settings.modes = modes;

    if (![display applySettings:settings]) {
        return nil;
    }

    CGDirectDisplayID did = display.displayID;
    if (did == kCGNullDirectDisplay) {
        return nil;
    }

    _display = display;
    _displayID = did;
    return self;
}

- (CGDirectDisplayID)displayID {
    return _displayID;
}

- (void)invalidate {
    _display = nil;
    _displayID = kCGNullDirectDisplay;
}

- (void)dealloc {
    [self invalidate];
}

@end
