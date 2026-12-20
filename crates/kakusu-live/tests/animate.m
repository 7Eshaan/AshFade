// Synthetic motion source for smoke.sh. No screenshots, input hooks or user data.
#import <AppKit/AppKit.h>
int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(40,80,320,96)
            styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
        window.level = NSFloatingWindowLevel;
        window.ignoresMouseEvents = YES;
        [window orderFrontRegardless];
        NSWindow *sample = [[NSWindow alloc] initWithContentRect:NSMakeRect(110,380,480,72)
            styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
        NSTextField *text = [NSTextField labelWithString:@"TOKEN=FakeValue123456789"];
        text.font = [NSFont monospacedSystemFontOfSize:22 weight:NSFontWeightRegular];
        text.textColor = NSColor.whiteColor;
        text.frame = NSMakeRect(10,12,460,40);
        [sample.contentView addSubview:text];
        NSView *control = [[NSView alloc] initWithFrame:NSMakeRect(416,8,56,56)];
        control.wantsLayer = YES;
        control.layer.backgroundColor = NSColor.whiteColor.CGColor;
        [sample.contentView addSubview:control];
        sample.backgroundColor = NSColor.blackColor;
        sample.level = NSFloatingWindowLevel;
        sample.ignoresMouseEvents = YES;
        [sample orderFrontRegardless];
        __block int phase = 0;
        [NSTimer scheduledTimerWithTimeInterval:1.0/60 repeats:YES block:^(NSTimer *timer) {
            if (!sample.visible) [sample orderFrontRegardless];
            window.backgroundColor = [NSColor colorWithHue:(phase++ % 360)/360.0
                                            saturation:0.45 brightness:0.65 alpha:1];
        }];
        [NSApp run];
    }
}
