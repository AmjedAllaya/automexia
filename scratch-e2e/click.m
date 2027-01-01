// Answers every question macOS is showing about who opens a file type, with the
// mouse. Usage: click use|keep
#import <Cocoa/Cocoa.h>

int main(int argc, char **argv) {
    @autoreleasepool {
        BOOL use = strcmp(argv[1], "use") == 0;
        int waited = 0;
        int clicks = 0;
        for (int turn = 0; turn < 12; turn++) {
            NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(
                kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
            CGRect found = CGRectZero;
            for (NSDictionary *window in list) {
                NSString *owner = window[(id)kCGWindowOwnerName];
                CGRect bounds;
                CGRectMakeWithDictionaryRepresentation(
                    (__bridge CFDictionaryRef)window[(id)kCGWindowBounds], &bounds);
                if (waited % 10 == 0) {
                    printf("window of %s %.0fx%.0f at %.0f,%.0f\n", owner.UTF8String,
                           bounds.size.width, bounds.size.height, bounds.origin.x, bounds.origin.y);
                }
                if (CGRectIsEmpty(found) && [owner isEqualToString:@"CoreServicesUIAgent"] &&
                    bounds.size.width > 150 && bounds.size.height > 150) {
                    found = bounds;
                }
            }
            if (CGRectIsEmpty(found)) {
                // The question can take a while to appear the first time.
                if (clicks == 0 && waited < 40) { waited++; turn--; sleep(1); continue; }
                break;
            }
            clicks++;
            CGPoint point = CGPointMake(CGRectGetMidX(found), CGRectGetMaxY(found) - (use ? 64 : 30));
            CGEventType kinds[] = { kCGEventMouseMoved, kCGEventLeftMouseDown, kCGEventLeftMouseUp };
            for (int i = 0; i < 3; i++) {
                CGEventRef event = CGEventCreateMouseEvent(NULL, kinds[i], point, kCGMouseButtonLeft);
                CGEventPost(kCGHIDEventTap, event);
                CFRelease(event);
                usleep(250000);
            }
            printf("clicked %s at %.0f,%.0f\n", argv[1], point.x, point.y);
            sleep(2);
        }
    }
    return 0;
}
