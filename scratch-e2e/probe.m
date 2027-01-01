// Asks Launch Services who opens the two content types, and tries each way of changing it.
#import <Cocoa/Cocoa.h>
#import <CoreServices/CoreServices.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

static NSArray *types(void) {
    return @[ @"public.unix-executable", @"com.apple.terminal.shell-script" ];
}

static NSString *handler(NSString *type, LSRolesMask role) {
    CFStringRef found = LSCopyDefaultRoleHandlerForContentType((__bridge CFStringRef)type, role);
    return found ? CFBridgingRelease(found) : @"none";
}

static void show(NSString *label) {
    for (NSString *type in types()) {
        NSURL *app = nil;
        if (@available(macOS 12.0, *)) {
            app = [[NSWorkspace sharedWorkspace]
                URLForApplicationToOpenContentType:[UTType typeWithIdentifier:type]];
        }
        printf("[%s] %s all=%s shell=%s workspace=%s\n", label.UTF8String, type.UTF8String,
               handler(type, kLSRolesAll).UTF8String, handler(type, kLSRolesShell).UTF8String,
               app.lastPathComponent.UTF8String ?: "none");
    }
    fflush(stdout);
}

int main(int argc, char **argv) {
    @autoreleasepool {
        NSString *mode = @(argv[1]);
        NSString *bundle = argc > 2 ? @(argv[2]) : @"";
        if ([mode isEqualToString:@"show"]) {
            show(bundle);
            return 0;
        }
        if ([mode isEqualToString:@"workspace"]) {
            NSURL *app = [NSURL fileURLWithPath:bundle];
            for (NSString *type in types()) {
                __block BOOL done = NO;
                if (@available(macOS 12.0, *)) {
                    [[NSWorkspace sharedWorkspace]
                        setDefaultApplicationAtURL:app
                                 toOpenContentType:[UTType typeWithIdentifier:type]
                                 completionHandler:^(NSError *error) {
                                     printf("workspace %s -> %s\n", type.UTF8String,
                                            error ? error.description.UTF8String : "ok");
                                     done = YES;
                                 }];
                }
                NSDate *limit = [NSDate dateWithTimeIntervalSinceNow:20];
                while (!done && [limit timeIntervalSinceNow] > 0) {
                    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.2]];
                }
                if (!done) printf("workspace %s -> no answer in 20 s\n", type.UTF8String);
            }
        } else {
            LSRolesMask role = [mode isEqualToString:@"set-shell"] ? kLSRolesShell : kLSRolesAll;
            for (NSString *type in types()) {
                OSStatus status = LSSetDefaultRoleHandlerForContentType(
                    (__bridge CFStringRef)type, role, (__bridge CFStringRef)bundle);
                printf("%s %s %s status=%d\n", mode.UTF8String, type.UTF8String, bundle.UTF8String,
                       (int)status);
            }
        }
        show(@"at once");
        [NSThread sleepForTimeInterval:8];
        show(@"after 8 s");
    }
    return 0;
}
