#import <XCTest/XCTest.h>

/// Two fingers side by side sliding together, which XCTest does not offer. In screen points.
/// `hold`: seconds at rest before lifting, so that it is not a flick.
void StreamTwoFingerDrag(CGPoint from, CGPoint to, NSTimeInterval seconds, NSTimeInterval hold);
