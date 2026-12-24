// Scripted runs never open on someone's real screen.
//
// A host's scripted mode (--capture) puts every window it opens (the app's
// and the stage) on the off-screen display SECANT_OFFSCREEN_DISPLAY names
// (its CGDirectDisplayID; start one with tools/vdisplay/ensure.sh). Without
// it the run refuses, unless --onscreen was passed. Live runs open where the
// system puts them. Shared by examples/depth, examples/host and
// kit/examples/gallery-mac; secant-shell does the same in Rust.

#import <Cocoa/Cocoa.h>

// AppKit drags a titled window back to the main display unless told not to.
@interface SecantPinnedWindow : NSWindow
@end
@implementation SecantPinnedWindow
- (NSRect)constrainFrameRect:(NSRect)frame toScreen:(NSScreen *)screen {
    return frame;
}
@end

// The screen a scripted run uses, nil for a live run (or a scripted one
// with --onscreen). Exits with a message saying what to do when there is
// no off-screen display.
static NSScreen *SecantScriptScreen(const char *program, BOOL scripted, BOOL onscreen) {
    if (!scripted) return nil;
    const char *value = getenv("SECANT_OFFSCREEN_DISPLAY");
    if (!value || !*value) {
        if (onscreen) return nil;
        fprintf(stderr,
                "%s: a scripted run opens its windows on an off-screen display, so they never cover anyone's work, "
                "and SECANT_OFFSCREEN_DISPLAY is not set. Start one and point at it:\n\n"
                "  export SECANT_OFFSCREEN_DISPLAY=$(tools/vdisplay/ensure.sh | sed 's/.*\"display\":\\([0-9]*\\).*/\\1/')\n\n"
                "or pass --onscreen to use the real screen.\n",
                program);
        exit(69);
    }
    unsigned long wanted = strtoul(value, NULL, 10);
    for (NSScreen *screen in NSScreen.screens)
        if ([screen.deviceDescription[@"NSScreenNumber"] unsignedLongValue] == wanted) return screen;
    fprintf(stderr,
            "%s: SECANT_OFFSCREEN_DISPLAY=%s names no connected display. The off-screen display may have stopped: run "
            "tools/vdisplay/ensure.sh and use the \"display\" it prints.\n",
            program, value);
    exit(69);
}

// `screen`, or the main screen when there is none.
static NSScreen *SecantScreenOr(NSScreen *screen) {
    return screen ? screen : NSScreen.mainScreen;
}

// A window whose content sits at `content` (global Cocoa coordinates), on
// `screen` and pinned there when one is given.
static NSWindow *SecantMakeWindow(NSRect content, NSWindowStyleMask style, NSScreen *screen) {
    if (!screen)
        return [[NSWindow alloc] initWithContentRect:content styleMask:style backing:NSBackingStoreBuffered defer:NO];
    NSRect local = content;
    local.origin.x -= screen.frame.origin.x;
    local.origin.y -= screen.frame.origin.y;
    NSWindow *window = [[SecantPinnedWindow alloc] initWithContentRect:local
                                                             styleMask:style
                                                               backing:NSBackingStoreBuffered
                                                                 defer:NO
                                                                screen:screen];
    [window setFrame:[window frameRectForContentRect:content] display:NO];
    return window;
}
