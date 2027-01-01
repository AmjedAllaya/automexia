// Answers every question macOS is showing about who opens a file type, with the
// mouse. Usage: click use|keep
#import <Cocoa/Cocoa.h>

int main(int argc, char **argv) {
    @autoreleasepool {
        // Usage: click use|keep <how many questions>. On a fresh test Mac the
        // questions can take several minutes to appear, so this waits for them.
        BOOL use = strcmp(argv[1], "use") == 0;
        int wanted = atoi(argv[2]);
        int clicks = 0;
        NSDate *start = [NSDate date];
        while (clicks < wanted && -[start timeIntervalSinceNow] < 420) {
            NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(
                kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
            CGRect found = CGRectZero;
            for (NSDictionary *window in list) {
                NSString *owner = window[(id)kCGWindowOwnerName];
                CGRect bounds;
                CGRectMakeWithDictionaryRepresentation(
                    (__bridge CFDictionaryRef)window[(id)kCGWindowBounds], &bounds);
                if ([owner isEqualToString:@"CoreServicesUIAgent"] &&
                    bounds.size.width > 150 && bounds.size.height > 150) {
                    found = bounds;
                    break;
                }
            }
            if (CGRectIsEmpty(found)) {
                sleep(1);
                continue;
            }
            printf("question %d seen after %.0f s\n", clicks + 1, -[start timeIntervalSinceNow]);
            sleep(2);
            CGPoint point = CGPointMake(CGRectGetMidX(found), CGRectGetMaxY(found) - (use ? 64 : 30));
            CGEventType kinds[] = { kCGEventMouseMoved, kCGEventLeftMouseDown, kCGEventLeftMouseUp };
            for (int i = 0; i < 3; i++) {
                CGEventRef event = CGEventCreateMouseEvent(NULL, kinds[i], point, kCGMouseButtonLeft);
                CGEventPost(kCGHIDEventTap, event);
                CFRelease(event);
                usleep(250000);
            }
            printf("clicked %s at %.0f,%.0f\n", argv[1], point.x, point.y);
            clicks++;
            sleep(2);
        }
        if (clicks < wanted) printf("only %d of %d questions appeared\n", clicks, wanted);
    }
    return 0;
}
