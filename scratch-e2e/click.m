// Answers every question macOS is showing about who opens a file type, with the
// mouse. Usage: click use|keep
#import <Cocoa/Cocoa.h>

// The questions on screen. A later one sits further down and to the right,
// on top of the earlier ones.
static NSArray<NSValue *> *questions(void) {
    NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
    NSMutableArray<NSValue *> *found = [NSMutableArray array];
    for (NSDictionary *window in list) {
        NSString *owner = window[(id)kCGWindowOwnerName];
        CGRect bounds;
        CGRectMakeWithDictionaryRepresentation(
            (__bridge CFDictionaryRef)window[(id)kCGWindowBounds], &bounds);
        if ([owner isEqualToString:@"CoreServicesUIAgent"] &&
            bounds.size.width > 150 && bounds.size.height > 150) {
            [found addObject:[NSValue valueWithRect:NSRectFromCGRect(bounds)]];
        }
    }
    [found sortUsingComparator:^NSComparisonResult(NSValue *a, NSValue *b) {
        return a.rectValue.origin.x > b.rectValue.origin.x ? NSOrderedAscending
                                                           : NSOrderedDescending;
    }];
    return found;
}

int main(int argc, char **argv) {
    @autoreleasepool {
        // Usage: click use|keep <how many questions>. On a fresh test Mac the
        // questions can take several minutes to appear, so this waits for them.
        BOOL use = strcmp(argv[1], "use") == 0;
        int wanted = atoi(argv[2]);
        int answered = 0;
        NSDate *start = [NSDate date];
        while (answered < wanted && -[start timeIntervalSinceNow] < 420) {
            NSArray<NSValue *> *before = questions();
            if (before.count == 0) {
                sleep(1);
                continue;
            }
            sleep(2);
            NSRect top = before.firstObject.rectValue;
            CGPoint point = CGPointMake(NSMidX(top), NSMaxY(top) - (use ? 64 : 30));
            CGEventType kinds[] = { kCGEventMouseMoved, kCGEventLeftMouseDown, kCGEventLeftMouseUp };
            for (int i = 0; i < 3; i++) {
                CGEventRef event = CGEventCreateMouseEvent(NULL, kinds[i], point, kCGMouseButtonLeft);
                CGEventPost(kCGHIDEventTap, event);
                CFRelease(event);
                usleep(250000);
            }
            sleep(3);
            if (questions().count < before.count) {
                answered++;
                printf("answered %s after %.0f s\n", argv[1], -[start timeIntervalSinceNow]);
            }
        }
        if (answered < wanted) printf("only %d of %d questions were answered\n", answered, wanted);
        printf("%lu questions left\n", (unsigned long)questions().count);
    }
    return 0;
}
