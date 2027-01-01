// Presses one key in whatever app is in front. Usage: key <virtual key code>
#import <Cocoa/Cocoa.h>

int main(int argc, char **argv) {
    CGKeyCode code = (CGKeyCode)atoi(argv[1]);
    for (int down = 1; down >= 0; down--) {
        CGEventRef event = CGEventCreateKeyboardEvent(NULL, code, down == 1);
        CGEventPost(kCGHIDEventTap, event);
        CFRelease(event);
        usleep(200000);
    }
    return 0;
}
