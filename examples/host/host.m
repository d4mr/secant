// A host that is not Rust. It owns the window, the content underneath, the
// Metal layer, the clock and the input, and reaches Secant only through the
// C functions exported by examples/embed_demo.rs. This is the arrangement
// Tangent has with Chromium: the browser owns the view, the UI draws into it.
//
//   examples/host/build.sh && target/host
//   target/host --light --hue 25
//   target/host --capture out/host.png      (scripted run, then exits; it opens on
//                                            the off-screen display $SECANT_OFFSCREEN_DISPLAY,
//                                            or the real screen with --onscreen)
//
// Keys: while a Secant field has focus (secant_demo_text_input_rect says
// so), key events go through the input method (interpretKeyEvents:), which
// answers with insertText: (text, sent as a commit), setMarkedText: (a
// composition) or doCommandBySelector: (a command key, sent to Secant as the
// key itself). Keys with cmd or ctrl, and every key when no field has focus,
// go to Secant directly. Whatever Secant does not use, a browser would pass
// to the page; here it is logged.

#import <Carbon/Carbon.h>
#import <Cocoa/Cocoa.h>
#import <QuartzCore/CAMetalLayer.h>

#include "../offscreen.h"

typedef struct Demo Demo;
Demo *secant_demo_new(void *layer, uint32_t width, uint32_t height, float scale, bool dark, float hue);
void secant_demo_resize(Demo *demo, uint32_t width, uint32_t height, float scale);
bool secant_demo_frame(Demo *demo, float dt);
bool secant_demo_pointer(Demo *demo, uint32_t kind, float x, float y);
bool secant_demo_scroll(Demo *demo, float x, float y, float dx, float dy, bool precise, uint32_t phase);
bool secant_demo_key(Demo *demo, bool down, uint32_t code, uint32_t ch, uint32_t modifiers, bool repeat);
bool secant_demo_compose(Demo *demo, const char *text, int64_t sel_start, int64_t sel_len);
bool secant_demo_commit(Demo *demo, const char *text);
bool secant_demo_text_input_rect(Demo *demo, float *out);
uint32_t secant_demo_cursor(Demo *demo);
void secant_demo_set_clipboard(Demo *demo, void *ctx, int64_t (*read)(void *, uint8_t *, size_t),
                               void (*write)(void *, const uint8_t *, size_t));
bool secant_demo_find(Demo *demo, const char *label, float *x, float *y);
void secant_demo_report(Demo *demo);
void secant_demo_free(Demo *demo);

// The system pasteboard, for Secant's copy and paste.
static int64_t pasteboard_read(void *ctx, uint8_t *buf, size_t cap) {
    NSString *text = [[NSPasteboard generalPasteboard] stringForType:NSPasteboardTypeString];
    if (!text) return -1;
    NSData *utf8 = [text dataUsingEncoding:NSUTF8StringEncoding];
    if (buf) memcpy(buf, utf8.bytes, MIN(cap, utf8.length));
    return (int64_t)utf8.length;
}
static void pasteboard_write(void *ctx, const uint8_t *bytes, size_t len) {
    NSString *text = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
    if (!text) return;
    [[NSPasteboard generalPasteboard] clearContents];
    [[NSPasteboard generalPasteboard] setString:text forType:NSPasteboardTypeString];
}

// Capturing our own window needs no screen-recording permission. The SDK
// marks CGWindowListCreateImage unavailable in favor of ScreenCaptureKit, so
// look it up at run time; the scripted run reports it if the system drops it.
#import <dlfcn.h>
typedef CGImageRef (*WindowCapture)(CGRect bounds, uint32_t option, uint32_t window, uint32_t imageOption);

// What the host draws underneath: stands in for the web page.
@interface PageView : NSView
@end
@implementation PageView
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    [[NSColor colorWithSRGBRed:0.98 green:0.96 blue:0.90 alpha:1] setFill];
    NSRectFill(self.bounds);
    [[NSColor colorWithSRGBRed:0.93 green:0.55 blue:0.25 alpha:1] setFill];
    for (CGFloat x = -self.bounds.size.height; x < self.bounds.size.width; x += 48) {
        NSBezierPath *stripe = [NSBezierPath bezierPath];
        [stripe moveToPoint:NSMakePoint(x, 0)];
        [stripe lineToPoint:NSMakePoint(x + 16, 0)];
        [stripe lineToPoint:NSMakePoint(x + 16 + self.bounds.size.height, self.bounds.size.height)];
        [stripe lineToPoint:NSMakePoint(x + self.bounds.size.height, self.bounds.size.height)];
        [stripe closePath];
        [stripe fill];
    }
    NSDictionary *attrs = @{
        NSFontAttributeName : [NSFont systemFontOfSize:15 weight:NSFontWeightSemibold],
        NSForegroundColorAttributeName : [NSColor colorWithSRGBRed:0.15 green:0.1 blue:0.05 alpha:1],
        NSBackgroundColorAttributeName : [NSColor colorWithSRGBRed:0.98 green:0.96 blue:0.90 alpha:1],
    };
    [@" Host content, drawn by AppKit under the Secant surface " drawAtPoint:NSMakePoint(280, 300) withAttributes:attrs];
}
@end

@interface SecantView : NSView <NSTextInputClient>
@property(nonatomic) Demo *demo;
@property(nonatomic, strong) NSEvent *interpreting;
@property(nonatomic) BOOL marked;
@property(nonatomic) uint32_t shownCursor;
@end
@implementation SecantView
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)wantsUpdateLayer { return YES; }
- (CALayer *)makeBackingLayer {
    CAMetalLayer *layer = [CAMetalLayer layer];
    layer.opaque = NO;
    return layer;
}
- (void)syncSize {
    CGFloat scale = self.window ? self.window.backingScaleFactor : 2.0;
    self.layer.contentsScale = scale;
    CGSize pixels = CGSizeMake(self.bounds.size.width * scale, self.bounds.size.height * scale);
    ((CAMetalLayer *)self.layer).drawableSize = pixels;
    if (self.demo) secant_demo_resize(self.demo, (uint32_t)pixels.width, (uint32_t)pixels.height, (float)scale);
}
- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    [self syncSize];
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    for (NSTrackingArea *area in self.trackingAreas) [self removeTrackingArea:area];
    NSTrackingAreaOptions options = NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect options:options owner:self userInfo:nil]];
}
- (void)pointer:(uint32_t)kind event:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (self.demo) secant_demo_pointer(self.demo, kind, (float)p.x, (float)p.y);
    [self syncCursor];
}
- (void)mouseMoved:(NSEvent *)event { [self pointer:0 event:event]; }
- (void)mouseDragged:(NSEvent *)event { [self pointer:0 event:event]; }
- (void)mouseDown:(NSEvent *)event {
    [self.window makeFirstResponder:self];
    [self pointer:1 event:event];
}
- (void)mouseUp:(NSEvent *)event { [self pointer:2 event:event]; }
- (void)mouseExited:(NSEvent *)event { [self pointer:3 event:event]; }

// Show the cursor the element under the pointer asks for.
- (void)syncCursor {
    if (!self.demo) return;
    uint32_t cursor = secant_demo_cursor(self.demo);
    if (cursor == self.shownCursor) return;
    self.shownCursor = cursor;
    switch (cursor) {
        case 1: [[NSCursor pointingHandCursor] set]; break;
        case 2: [[NSCursor IBeamCursor] set]; break;
        case 3: [[NSCursor openHandCursor] set]; break;
        case 4: [[NSCursor closedHandCursor] set]; break;
        case 5: [[NSCursor operationNotAllowedCursor] set]; break;
        case 6: [[NSCursor resizeLeftRightCursor] set]; break;
        case 7: [[NSCursor resizeUpDownCursor] set]; break;
        case 8: [[NSCursor crosshairCursor] set]; break;
        default: [[NSCursor arrowCursor] set]; break;
    }
}

- (void)scrollWheel:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    uint32_t phase = 0;
    if (event.momentumPhase != NSEventPhaseNone) {
        phase = (event.momentumPhase & (NSEventPhaseEnded | NSEventPhaseCancelled)) ? 5 : 4;
    } else if (event.phase & NSEventPhaseBegan) {
        phase = 1;
    } else if (event.phase & (NSEventPhaseChanged | NSEventPhaseStationary)) {
        phase = 2;
    } else if (event.phase & (NSEventPhaseEnded | NSEventPhaseCancelled)) {
        phase = 3;
    } else if (event.phase & NSEventPhaseMayBegin) {
        return;
    }
    if (!self.demo || !secant_demo_scroll(self.demo, (float)p.x, (float)p.y, (float)event.scrollingDeltaX,
                                          (float)event.scrollingDeltaY, event.hasPreciseScrollingDeltas, phase)) {
        // Nothing in Secant scrolls here: a browser scrolls the page.
        [super scrollWheel:event];
    }
}

// --- Keys -----------------------------------------------------------------

static uint32_t secant_modifiers(NSEventModifierFlags flags) {
    return ((flags & NSEventModifierFlagShift) ? 1 : 0) | ((flags & NSEventModifierFlagControl) ? 2 : 0) |
           ((flags & NSEventModifierFlagOption) ? 4 : 0) | ((flags & NSEventModifierFlagCommand) ? 8 : 0);
}

- (BOOL)sendKey:(NSEvent *)event down:(BOOL)down {
    if (!self.demo) return NO;
    uint32_t code = 0, ch = 0;
    switch (event.keyCode) {
        case kVK_Return: case kVK_ANSI_KeypadEnter: code = 1; break;
        case kVK_Tab: code = 2; break;
        case kVK_Escape: code = 3; break;
        case kVK_Delete: code = 4; break;
        case kVK_ForwardDelete: code = 5; break;
        case kVK_LeftArrow: code = 6; break;
        case kVK_RightArrow: code = 7; break;
        case kVK_UpArrow: code = 8; break;
        case kVK_DownArrow: code = 9; break;
        case kVK_Home: code = 10; break;
        case kVK_End: code = 11; break;
        case kVK_PageUp: code = 12; break;
        case kVK_PageDown: code = 13; break;
        default: {
            NSString *chars = event.charactersIgnoringModifiers;
            if (chars.length == 0) return NO;
            ch = (uint32_t)[chars characterAtIndex:0];
            if (CFStringIsSurrogateHighCharacter((UniChar)ch) && chars.length > 1)
                ch = (uint32_t)CFStringGetLongCharacterForSurrogatePair((UniChar)ch, [chars characterAtIndex:1]);
            if (ch >= 0xF700 && ch <= 0xF8FF) return NO;  // function keys Secant does not know
        }
    }
    BOOL repeat = down && event.isARepeat;
    return secant_demo_key(self.demo, down, code, ch, secant_modifiers(event.modifierFlags), repeat);
}

- (BOOL)textInputActive {
    float rect[4];
    return self.demo && secant_demo_text_input_rect(self.demo, rect);
}

- (void)keyDown:(NSEvent *)event {
    BOOL command = (event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl)) != 0;
    if (!command && [self textInputActive]) {
        self.interpreting = event;
        [self interpretKeyEvents:@[ event ]];
        self.interpreting = nil;
        return;
    }
    if (![self sendKey:event down:YES]) [self unhandled:event];
}
- (void)keyUp:(NSEvent *)event { [self sendKey:event down:NO]; }
- (void)unhandled:(NSEvent *)event {
    // A browser host forwards the key to the page here.
    fprintf(stderr, "host: key %u not used by Secant\n", event.keyCode);
}

// --- NSTextInputClient ------------------------------------------------------

- (void)doCommandBySelector:(SEL)selector {
    // The input method saw a command key (an arrow, delete, return..):
    // Secant applies its own macOS key conventions to the key itself.
    NSEvent *event = self.interpreting ?: NSApp.currentEvent;
    if (event.type == NSEventTypeKeyDown && ![self sendKey:event down:YES]) [self unhandled:event];
}
- (void)insertText:(id)string replacementRange:(NSRange)range {
    NSString *text = [string isKindOfClass:[NSAttributedString class]] ? [string string] : string;
    self.marked = NO;
    if (self.demo) secant_demo_commit(self.demo, text.UTF8String);
}
- (void)setMarkedText:(id)string selectedRange:(NSRange)selected replacementRange:(NSRange)range {
    NSString *text = [string isKindOfClass:[NSAttributedString class]] ? [string string] : string;
    self.marked = text.length > 0;
    int64_t start = selected.location == NSNotFound ? -1 : (int64_t)selected.location;
    if (self.demo) secant_demo_compose(self.demo, text.UTF8String, start, (int64_t)selected.length);
}
- (void)unmarkText {
    self.marked = NO;
}
- (BOOL)hasMarkedText { return self.marked; }
- (NSRange)markedRange { return self.marked ? NSMakeRange(0, 0) : NSMakeRange(NSNotFound, 0); }
- (NSRange)selectedRange { return NSMakeRange(0, 0); }
- (NSArray<NSAttributedStringKey> *)validAttributesForMarkedText { return @[]; }
- (NSAttributedString *)attributedSubstringForProposedRange:(NSRange)range actualRange:(NSRangePointer)actual {
    return nil;
}
- (NSUInteger)characterIndexForPoint:(NSPoint)point { return NSNotFound; }
// Where the candidate window goes: the caret or the composed text, which
// Secant reports in logical pixels from the view's top-left.
- (NSRect)firstRectForCharacterRange:(NSRange)range actualRange:(NSRangePointer)actual {
    float r[4] = {0, 0, 0, 0};
    if (self.demo) secant_demo_text_input_rect(self.demo, r);
    NSRect inView = NSMakeRect(r[0], r[1], r[2], r[3]);
    NSRect inWindow = [self convertRect:inView toView:nil];
    return self.window ? [self.window convertRectToScreen:inWindow] : inWindow;
}
@end

@interface Host : NSObject <NSApplicationDelegate>
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic, strong) SecantView *secant;
@property(nonatomic, copy) NSString *capturePath;
@property(nonatomic, strong) NSScreen *screen;
@property(nonatomic) BOOL dark;
@property(nonatomic) float hue;
@property(nonatomic) NSInteger frames;
@property(nonatomic) CFTimeInterval last;
@end
@implementation Host
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSRect visible = SecantScreenOr(self.screen).visibleFrame;
    NSRect frame = NSMakeRect(NSMinX(visible) + 200, NSMinY(visible) + 200, 760, 420);
    self.window = SecantMakeWindow(frame, NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable,
                                   self.screen);
    if (self.capturePath) self.window.ignoresMouseEvents = YES;
    self.window.title = @"Secant in a host-owned view";
    NSView *content = self.window.contentView;
    PageView *page = [[PageView alloc] initWithFrame:content.bounds];
    page.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [content addSubview:page];

    self.secant = [[SecantView alloc] initWithFrame:content.bounds];
    self.secant.wantsLayer = YES;
    self.secant.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [content addSubview:self.secant];
    [self.window orderFrontRegardless];

    CGFloat scale = self.window.backingScaleFactor;
    NSSize size = self.secant.bounds.size;
    self.secant.demo = secant_demo_new((__bridge void *)self.secant.layer, (uint32_t)(size.width * scale),
                                       (uint32_t)(size.height * scale), (float)scale, self.dark, self.hue);
    if (!self.secant.demo) {
        fprintf(stderr, "host: secant_demo_new failed\n");
        exit(1);
    }
    secant_demo_set_clipboard(self.secant.demo, NULL, pasteboard_read, pasteboard_write);
    [self.window makeFirstResponder:self.secant];
    [self.secant syncSize];
    self.last = CACurrentMediaTime();
    NSTimer *timer = [NSTimer timerWithTimeInterval:1.0 / 120.0 target:self selector:@selector(tick) userInfo:nil repeats:YES];
    [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
}
- (void)tick {
    CFTimeInterval now = CACurrentMediaTime();
    float dt = (float)(now - self.last);
    self.last = now;
    self.frames += 1;
    if (self.capturePath) [self script];
    secant_demo_frame(self.secant.demo, dt);
}
// A scripted run: drive the UI by label, then save what is on screen.
- (void)script {
    float x, y;
    if (self.frames == 30 && secant_demo_find(self.secant.demo, "New tab", &x, &y)) {
        secant_demo_pointer(self.secant.demo, 1, x, y);
        secant_demo_pointer(self.secant.demo, 2, x, y);
    }
    if (self.frames == 60 && secant_demo_find(self.secant.demo, "wgpu docs", &x, &y)) {
        secant_demo_pointer(self.secant.demo, 0, x, y);
    }
    // Type into the address field through the same NSTextInputClient
    // methods AppKit's input methods call: a composition, then commits.
    if (self.frames == 80 && secant_demo_find(self.secant.demo, "Address", &x, &y)) {
        secant_demo_pointer(self.secant.demo, 1, x, y);
        secant_demo_pointer(self.secant.demo, 2, x, y);
    }
    if (self.frames == 84) [self.secant insertText:@"secant" replacementRange:NSMakeRange(NSNotFound, 0)];
    if (self.frames == 86)
        [self.secant setMarkedText:@"de" selectedRange:NSMakeRange(2, 0) replacementRange:NSMakeRange(NSNotFound, 0)];
    if (self.frames == 88) {
        float r[4];
        if (secant_demo_text_input_rect(self.secant.demo, r))
            printf("host: candidate window at %.1f,%.1f %.1fx%.1f while composing\n", r[0], r[1], r[2], r[3]);
        [self.secant insertText:@".dev" replacementRange:NSMakeRange(NSNotFound, 0)];
    }
    // Shift-option-left selects the last word, as a key would: command
    // keys come back from the input method through doCommandBySelector:.
    if (self.frames == 90) {
        NSEvent *key = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                                   modifierFlags:NSEventModifierFlagShift | NSEventModifierFlagOption timestamp:0
                                    windowNumber:self.window.windowNumber context:nil characters:@"\uF702"
                     charactersIgnoringModifiers:@"\uF702" isARepeat:NO keyCode:kVK_LeftArrow];
        self.secant.interpreting = key;
        [self.secant doCommandBySelector:@selector(moveWordLeftAndModifySelection:)];
        self.secant.interpreting = nil;
    }
    // A trackpad flick over the history list: fingers, then momentum.
    if (self.frames >= 100 && self.frames <= 130 && secant_demo_find(self.secant.demo, "History", &x, &y)) {
        uint32_t phase = self.frames == 100 ? 1 : self.frames < 115 ? 2 : self.frames == 115 ? 3 : self.frames < 130 ? 4 : 5;
        float dy = phase == 1 || phase == 3 || phase == 5 ? 0 : (phase == 2 ? -11 : -9);
        if (!secant_demo_scroll(self.secant.demo, x, y, 0, dy, true, phase))
            fprintf(stderr, "host: the history list did not take the scroll\n");
    }
    if (self.frames == 200) {
        WindowCapture capture = (WindowCapture)dlsym(RTLD_DEFAULT, "CGWindowListCreateImage");
        CGImageRef image = capture ? capture(CGRectNull, 1 << 3 /* including window */,
                                             (uint32_t)self.window.windowNumber, 1 << 0 /* ignore framing */)
                                   : NULL;
        if (!image) {
            fprintf(stderr, "host: the window could not be captured\n");
            exit(2);
        }
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:image];
        NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        [png writeToFile:self.capturePath atomically:YES];
        printf("host: captured %zux%zu to %s after %ld frames; layer opaque: %d\n", CGImageGetWidth(image),
               CGImageGetHeight(image), self.capturePath.UTF8String, (long)self.frames, self.secant.layer.opaque);
        secant_demo_report(self.secant.demo);
        secant_demo_free(self.secant.demo);
        exit(0);
    }
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)app { return YES; }
@end

int main(int argc, const char **argv) {
    @autoreleasepool {
        Host *host = [Host new];
        host.dark = YES;
        host.hue = 265;
        BOOL onscreen = NO;
        for (int i = 1; i < argc; i++) {
            if (!strcmp(argv[i], "--light")) host.dark = NO;
            if (!strcmp(argv[i], "--hue") && i + 1 < argc) host.hue = atof(argv[++i]);
            if (!strcmp(argv[i], "--capture") && i + 1 < argc) host.capturePath = @(argv[++i]);
            if (!strcmp(argv[i], "--onscreen")) onscreen = YES;
        }
        NSApplication *app = [NSApplication sharedApplication];
        host.screen = SecantScriptScreen("host", host.capturePath != nil, onscreen);
        // A scripted run stays out of the Dock and does not take focus.
        [app setActivationPolicy:host.capturePath ? NSApplicationActivationPolicyAccessory : NSApplicationActivationPolicyRegular];
        app.delegate = host;
        [app run];
    }
    return 0;
}
