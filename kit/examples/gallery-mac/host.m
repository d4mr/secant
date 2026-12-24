// The kit gallery in a real window: the system's behind-window blur under a
// transparent Metal layer, the gallery (kit/examples/gallery_host.rs) drawn
// over it. The System material cuts through to that blur.
//
//   kit/examples/gallery-mac/build.sh && target/gallery-host
//   target/gallery-host --light             start in light
//   target/gallery-host --capture out       scripted: saves PNGs, then exits, on the
//                                           off-screen display $SECANT_OFFSCREEN_DISPLAY
//                                           (--onscreen to use the real screen)
//
// Keys: Tab, arrows, space and Enter drive the controls; typing goes to a
// focused field; elsewhere d switches light and dark and s cycles the seed.

#import <Cocoa/Cocoa.h>
#import <QuartzCore/CAMetalLayer.h>
#import <dlfcn.h>

#include "../../../examples/offscreen.h"

typedef struct Gallery Gallery;
Gallery *gallery_new(void *layer, uint32_t width, uint32_t height, float scale, bool dark);
void gallery_resize(Gallery *gallery, uint32_t width, uint32_t height, float scale);
bool gallery_frame(Gallery *gallery, float dt);
bool gallery_pointer(Gallery *gallery, uint32_t kind, float x, float y);
bool gallery_key(Gallery *gallery, uint32_t special, uint32_t ch, bool shift, bool cmd);
bool gallery_dark(Gallery *gallery);
void gallery_stats(Gallery *gallery, uint32_t *out);
void gallery_free(Gallery *gallery);

typedef CGImageRef (*WindowCapture)(CGRect bounds, uint32_t option, uint32_t window, uint32_t imageOption);

static uint32_t specialKey(unsigned short code) {
    switch (code) {
    case 36: case 76: return 1; // return, enter
    case 48: return 2;          // tab
    case 53: return 3;          // escape
    case 51: return 4;          // backspace
    case 117: return 5;         // forward delete
    case 123: return 6;
    case 124: return 7;
    case 126: return 8;
    case 125: return 9;
    case 115: return 10;
    case 119: return 11;
    default: return 0;
    }
}

@interface SecantView : NSView
@property(nonatomic) Gallery *gallery;
@end
@implementation SecantView
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)keyDown:(NSEvent *)event {
    if (!self.gallery) return;
    NSEventModifierFlags flags = event.modifierFlags;
    bool shift = flags & NSEventModifierFlagShift, cmd = flags & NSEventModifierFlagCommand;
    uint32_t special = specialKey(event.keyCode);
    BOOL used = NO;
    if (special) {
        used = gallery_key(self.gallery, special, 0, shift, cmd);
    } else {
        NSString *chars = cmd ? event.charactersIgnoringModifiers : event.characters;
        for (NSUInteger i = 0; i < chars.length; i++) used |= gallery_key(self.gallery, 0, [chars characterAtIndex:i], shift, cmd);
    }
    if (!used) [super keyDown:event];
    [self matchAppearance];
}
- (void)matchAppearance {
    NSString *name = gallery_dark(self.gallery) ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua;
    if (![self.window.appearance.name isEqualToString:name]) self.window.appearance = [NSAppearance appearanceNamed:name];
}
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
    if (self.gallery) gallery_resize(self.gallery, (uint32_t)pixels.width, (uint32_t)pixels.height, (float)scale);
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
- (bool)pointer:(uint32_t)kind event:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    return self.gallery && gallery_pointer(self.gallery, kind, (float)p.x, (float)p.y);
}
- (void)mouseMoved:(NSEvent *)event { [self pointer:0 event:event]; }
- (void)mouseDragged:(NSEvent *)event { [self pointer:0 event:event]; }
- (void)mouseDown:(NSEvent *)event {
    if (![self pointer:1 event:event]) [self.window performWindowDragWithEvent:event];
}
- (void)mouseUp:(NSEvent *)event { [self pointer:2 event:event]; }
- (void)mouseExited:(NSEvent *)event { [self pointer:3 event:event]; }
@end

@interface Host : NSObject <NSApplicationDelegate>
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic, strong) SecantView *secant;
@property(nonatomic, copy) NSString *captureDir;
@property(nonatomic, strong) NSScreen *screen;
@property(nonatomic) BOOL light;
@property(nonatomic) NSInteger frames;
@property(nonatomic) CFTimeInterval last;
@end
@implementation Host
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSRect screen = SecantScreenOr(self.screen).visibleFrame;
    CGFloat w = MIN(1220, screen.size.width - 40), h = MIN(760, screen.size.height - 40);
    NSRect frame = NSMakeRect(NSMidX(screen) - w / 2, NSMidY(screen) - h / 2, w, h);
    NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable |
                              NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView;
    self.window = SecantMakeWindow(frame, style, self.screen);
    if (self.captureDir) self.window.ignoresMouseEvents = YES;
    self.window.titlebarAppearsTransparent = YES;
    self.window.titleVisibility = NSWindowTitleHidden;
    self.window.opaque = NO;
    self.window.backgroundColor = NSColor.clearColor;
    self.window.releasedWhenClosed = NO;
    self.window.appearance = [NSAppearance appearanceNamed:self.light ? NSAppearanceNameAqua : NSAppearanceNameDarkAqua];

    NSVisualEffectView *blur = [[NSVisualEffectView alloc] initWithFrame:self.window.contentView.bounds];
    blur.material = NSVisualEffectMaterialHUDWindow;
    blur.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    blur.state = NSVisualEffectStateActive;
    blur.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    self.window.contentView = blur;

    self.secant = [[SecantView alloc] initWithFrame:blur.bounds];
    self.secant.wantsLayer = YES;
    self.secant.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [blur addSubview:self.secant];
    [self.window orderFrontRegardless];

    CGFloat scale = self.window.backingScaleFactor;
    NSSize size = self.secant.bounds.size;
    self.secant.gallery = gallery_new((__bridge void *)self.secant.layer, (uint32_t)(size.width * scale),
                                      (uint32_t)(size.height * scale), (float)scale, !self.light);
    if (!self.secant.gallery) {
        fprintf(stderr, "gallery: gallery_new failed\n");
        exit(1);
    }
    [self.secant syncSize];
    [self.window makeFirstResponder:self.secant];
    self.last = CACurrentMediaTime();
    NSTimer *timer = [NSTimer timerWithTimeInterval:1.0 / 120.0 target:self selector:@selector(tick) userInfo:nil repeats:YES];
    [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
}
- (void)tick {
    CFTimeInterval now = CACurrentMediaTime();
    float dt = (float)(now - self.last);
    self.last = now;
    self.frames += 1;
    gallery_frame(self.secant.gallery, dt);
    if (self.captureDir) [self script];
}
- (void)save:(NSString *)name {
    WindowCapture capture = (WindowCapture)dlsym(RTLD_DEFAULT, "CGWindowListCreateImage");
    NSRect f = self.window.frame;
    CGFloat primary = NSScreen.screens.firstObject.frame.size.height;
    CGRect bounds = CGRectMake(f.origin.x, primary - NSMaxY(f), f.size.width, f.size.height);
    CGImageRef image = capture ? capture(bounds, 1 << 0 /* on screen only */, 0, 0) : NULL;
    if (!image) {
        fprintf(stderr, "gallery: the window could not be captured\n");
        exit(2);
    }
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:image];
    NSString *path = [NSString stringWithFormat:@"%@/gallery-host-%@.png", self.captureDir, name];
    [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:path atomically:YES];
    uint32_t stats[4] = {0};
    gallery_stats(self.secant.gallery, stats);
    printf("gallery: saved %s (%zux%zu); last frame %u passes, %u draws, %u instances, %u blur chains\n",
           path.UTF8String, CGImageGetWidth(image), CGImageGetHeight(image), stats[0], stats[1], stats[2], stats[3]);
    CGImageRelease(image);
}
// Four looks, a second each: the first seed dark and light, then the next
// seed dark and light.
- (void)script {
    const NSInteger span = 90;
    NSInteger step = (self.frames - 1) / span, at = (self.frames - 1) % span;
    static NSString *names[] = {@"seed0-dark", @"seed0-light", @"seed1-light", @"seed1-dark"};
    if (step >= 4) {
        gallery_free(self.secant.gallery);
        self.secant.gallery = NULL;
        exit(0);
    }
    if (at == 0 && step > 0) {
        // d flips light and dark; s moves to the next seed.
        gallery_key(self.secant.gallery, 0, step == 2 ? 's' : 'd', false, false);
        [self.secant matchAppearance];
    }
    if (at == span - 1) [self save:names[step]];
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)app { return YES; }
@end

int main(int argc, const char **argv) {
    @autoreleasepool {
        Host *host = [Host new];
        BOOL onscreen = NO;
        for (int i = 1; i < argc; i++) {
            if (!strcmp(argv[i], "--light")) host.light = YES;
            if (!strcmp(argv[i], "--capture") && i + 1 < argc) host.captureDir = @(argv[++i]);
            if (!strcmp(argv[i], "--onscreen")) onscreen = YES;
        }
        NSApplication *app = [NSApplication sharedApplication];
        host.screen = SecantScriptScreen("gallery", host.captureDir != nil, onscreen);
        [app setActivationPolicy:host.captureDir ? NSApplicationActivationPolicyAccessory : NSApplicationActivationPolicyRegular];
        app.delegate = host;
        if (!host.captureDir) [app activateIgnoringOtherApps:YES];
        [app run];
    }
    return 0;
}
