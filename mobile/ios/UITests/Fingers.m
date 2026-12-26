#import "Fingers.h"

// Private to XCTest and used only by this test bundle, never by the app.
@protocol StreamPointerPath
- (id)initForTouchAtPoint:(CGPoint)point offset:(NSTimeInterval)offset;
- (void)moveToPoint:(CGPoint)point atOffset:(NSTimeInterval)offset;
- (void)liftUpAtOffset:(NSTimeInterval)offset;
@end
@protocol StreamEventRecord
- (id)initWithName:(NSString *)name interfaceOrientation:(UIInterfaceOrientation)orientation;
- (void)addPointerEventPath:(id)path;
- (BOOL)synthesizeWithError:(NSError **)error;
@end

void StreamTwoFingerDrag(CGPoint from, CGPoint to, NSTimeInterval seconds, NSTimeInterval hold) {
    id<StreamEventRecord> record = [[NSClassFromString(@"XCSynthesizedEventRecord") alloc]
        initWithName:@"two-finger drag" interfaceOrientation:UIInterfaceOrientationPortrait];
    for (int side = -1; side <= 1; side += 2) {
        const CGFloat apart = side * 30;
        // The second finger lands a little later, as in a hand.
        const NSTimeInterval start = side > 0 ? 0.02 : 0;
        id<StreamPointerPath> path = [[NSClassFromString(@"XCPointerEventPath") alloc]
            initForTouchAtPoint:CGPointMake(from.x + apart, from.y) offset:start];
        const int steps = 20;
        for (int i = 1; i <= steps; i++) {
            const CGFloat part = (CGFloat)i / steps;
            [path moveToPoint:CGPointMake(from.x + (to.x - from.x) * part + apart, from.y + (to.y - from.y) * part)
                     atOffset:0.05 + seconds * part];
        }
        [path liftUpAtOffset:0.05 + seconds + hold];
        [record addPointerEventPath:path];
    }
    NSError *error = nil;
    XCTAssertTrue([record synthesizeWithError:&error], @"%@", error);
}
