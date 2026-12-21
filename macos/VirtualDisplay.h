#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>

NS_ASSUME_NONNULL_BEGIN

@interface StreamVirtualDisplay : NSObject

@property (nonatomic, readonly) CGDirectDisplayID displayID;

+ (BOOL)isAvailable;

- (nullable instancetype)initWithWidth:(NSUInteger)width
                                height:(NSUInteger)height
                           refreshRate:(double)hz
                                 hiDPI:(BOOL)hiDPI
                                  name:(NSString *)name;

- (void)invalidate;

@end

NS_ASSUME_NONNULL_END
