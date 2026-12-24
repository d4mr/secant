// Translucent windows whose color depends on what is behind them.
//
// The host owns each window and puts the system's behind-window blur under
// a transparent Metal layer. Secant (examples/depth_demo.rs) cuts through to
// that blur, lays a frame gradient over it and draws the UI on top. Drag
// a window around: the tint stays, the color underneath changes.
//
//   examples/depth/build.sh && target/depth
//   target/depth --cover 0.5              less tint, more desktop
//   target/depth --glass deep             frame material: system, thin,
//                                         regular, thick or deep
//   target/depth --material sidebar       the system blur: hud, sidebar,
//                                         popover, menu, window, under-window
//                                         or an NSVisualEffectMaterial number
//   target/depth --seed 0.2,0.8,200       theme seed L,S,hue for every pane
//   target/depth --capture out            scripted: saves PNGs, then exits, on the
//                                         off-screen display $SECANT_OFFSCREEN_DISPLAY
//                                         (--onscreen to use the real screen)
//
// Keys while a window is focused: g cycles the frame material, h turns the
// hue, [ and ] change the cover, m cycles the system blur material.

#import <Cocoa/Cocoa.h>
#import <QuartzCore/CAMetalLayer.h>
#import <dlfcn.h>

#include "../offscreen.h"

typedef struct Depth Depth;
Depth *depth_new(void *layer, uint32_t width, uint32_t height, float scale, float hue, float cover, uint32_t glass,
                 float seed_l, float seed_s);
void depth_resize(Depth *depth, uint32_t width, uint32_t height, float scale);
bool depth_frame(Depth *depth, float dt);
bool depth_pointer(Depth *depth, uint32_t kind, float x, float y);
bool depth_key(Depth *depth, uint32_t ch);
void depth_stats(Depth *depth, uint32_t *out);
void depth_free(Depth *depth);

typedef CGImageRef (*WindowCapture)(CGRect bounds, uint32_t option, uint32_t window, uint32_t imageOption);

@interface SecantView : NSView
@property(nonatomic) Depth *depth;
@property(nonatomic, copy) void (^onKey)(NSString *chars);
@end
@implementation SecantView
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)keyDown:(NSEvent *)event {
    NSString *chars = event.charactersIgnoringModifiers;
    BOOL used = NO;
    for (NSUInteger i = 0; i < chars.length; i++) used |= self.depth && depth_key(self.depth, [chars characterAtIndex:i]);
    if (!used && self.onKey) self.onKey(chars);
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
    if (self.depth) depth_resize(self.depth, (uint32_t)pixels.width, (uint32_t)pixels.height, (float)scale);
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
    return self.depth && depth_pointer(self.depth, kind, (float)p.x, (float)p.y);
}
- (void)mouseMoved:(NSEvent *)event { [self pointer:0 event:event]; }
- (void)mouseDown:(NSEvent *)event {
    // Anywhere that is not a button drags the window.
    if (![self pointer:1 event:event]) [self.window performWindowDragWithEvent:event];
}
- (void)mouseUp:(NSEvent *)event { [self pointer:2 event:event]; }
- (void)mouseExited:(NSEvent *)event { [self pointer:3 event:event]; }
@end

// A stand-in desktop for scripted runs: without screen-recording permission
// a capture sees only this process's windows, so the run brings its own
// colorful backdrop for the windows to sit over.
@interface StageView : NSView
@end
@implementation StageView
- (void)drawRect:(NSRect)dirty {
    NSRect b = self.bounds;
    [[NSColor colorWithSRGBRed:0.05 green:0.0 blue:0.01 alpha:1] setFill];
    NSRectFill(b);
    struct { CGFloat x, y, r; CGFloat c[3]; } blobs[] = {
        {0.80, 0.95, 0.55, {1.00, 0.62, 0.05}},
        {0.45, 0.60, 0.50, {0.55, 0.02, 0.02}},
        {0.10, 0.05, 0.40, {0.95, 0.30, 0.02}},
        {0.95, 0.20, 0.35, {0.30, 0.05, 0.45}},
        {0.25, 0.90, 0.30, {0.05, 0.25, 0.60}},
    };
    for (int i = 0; i < 5; i++) {
        NSColor *core = [NSColor colorWithSRGBRed:blobs[i].c[0] green:blobs[i].c[1] blue:blobs[i].c[2] alpha:1];
        NSGradient *g = [[NSGradient alloc] initWithStartingColor:core endingColor:[core colorWithAlphaComponent:0]];
        NSPoint center = NSMakePoint(b.size.width * blobs[i].x, b.size.height * blobs[i].y);
        [g drawFromCenter:center radius:0 toCenter:center radius:b.size.width * blobs[i].r options:0];
    }
}
@end

@interface Pane : NSObject
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic, strong) SecantView *secant;
@property(nonatomic, copy) NSString *name;
@end
@implementation Pane
@end

@interface Host : NSObject <NSApplicationDelegate>
@property(nonatomic, strong) NSMutableArray<Pane *> *panes;
@property(nonatomic, strong) NSWindow *stage;
@property(nonatomic, copy) NSString *captureDir;
@property(nonatomic, strong) NSScreen *screen;
@property(nonatomic) float cover;
@property(nonatomic) NSInteger material;
@property(nonatomic) uint32_t glass;
@property(nonatomic) float seedL, seedS, seedHue;
@property(nonatomic) BOOL seedGiven;
@property(nonatomic) NSInteger frames;
@property(nonatomic) CFTimeInterval last;
@end
@implementation Host
- (Pane *)paneNamed:(NSString *)name hue:(float)hue frame:(NSRect)frame {
    Pane *pane = [Pane new];
    pane.name = name;
    NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable |
                              NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView;
    pane.window = SecantMakeWindow(frame, style, self.screen);
    pane.window.titlebarAppearsTransparent = YES;
    pane.window.titleVisibility = NSWindowTitleHidden;
    pane.window.opaque = NO;
    pane.window.backgroundColor = NSColor.clearColor;
    pane.window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    pane.window.releasedWhenClosed = NO;

    // The system's blur of whatever is behind the window. Always active, so
    // the window keeps its depth when it is not the key window.
    NSVisualEffectView *blur = [[NSVisualEffectView alloc] initWithFrame:pane.window.contentView.bounds];
    if (self.seedGiven) hue = self.seedHue;
    blur.material = (NSVisualEffectMaterial)self.material;
    blur.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    blur.state = NSVisualEffectStateActive;
    blur.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    pane.window.contentView = blur;

    pane.secant = [[SecantView alloc] initWithFrame:blur.bounds];
    pane.secant.wantsLayer = YES;
    pane.secant.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [blur addSubview:pane.secant];
    if (self.captureDir) pane.window.ignoresMouseEvents = YES;
    [pane.window orderFrontRegardless];

    CGFloat scale = pane.window.backingScaleFactor;
    NSSize size = pane.secant.bounds.size;
    pane.secant.depth = depth_new((__bridge void *)pane.secant.layer, (uint32_t)(size.width * scale),
                                  (uint32_t)(size.height * scale), (float)scale, hue, self.cover, self.glass,
                                  self.seedL, self.seedS);
    if (!pane.secant.depth) {
        fprintf(stderr, "depth: depth_new failed\n");
        exit(1);
    }
    [pane.secant syncSize];
    __weak Host *weakSelf = self;
    pane.secant.onKey = ^(NSString *chars) {
        if ([chars isEqualToString:@"m"]) [weakSelf nextMaterial];
    };
    [pane.window makeFirstResponder:pane.secant];
    return pane;
}
// The system blur materials worth trying behind a dark frame.
- (void)nextMaterial {
    static const NSInteger cycle[] = {13, 7, 21, 6, 5, 12, 15};
    NSInteger count = sizeof(cycle) / sizeof(cycle[0]), next = cycle[0];
    for (NSInteger i = 0; i < count; i++)
        if (cycle[i] == self.material) next = cycle[(i + 1) % count];
    self.material = next;
    for (Pane *pane in self.panes) ((NSVisualEffectView *)pane.window.contentView).material = (NSVisualEffectMaterial)next;
    fprintf(stderr, "depth: system material %ld\n", (long)next);
}
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSRect screen = SecantScreenOr(self.screen).visibleFrame;
    CGFloat w = MIN(900, screen.size.width - 60), h = MIN(760, screen.size.height - 60);
    CGFloat top = NSMaxY(screen) - h - 20;
    self.panes = [NSMutableArray array];
    if (self.captureDir) {
        NSRect whole = SecantScreenOr(self.screen).frame;
        self.stage = SecantMakeWindow(whole, NSWindowStyleMaskBorderless, self.screen);
        self.stage.ignoresMouseEvents = YES;
        self.stage.contentView = [[StageView alloc] initWithFrame:NSMakeRect(0, 0, whole.size.width, whole.size.height)];
        self.stage.releasedWhenClosed = NO;
        [self.stage orderFrontRegardless];
    }
    // Three tints over three parts of the desktop.
    [self.panes addObject:[self paneNamed:@"indigo" hue:283 frame:NSMakeRect(NSMinX(screen) + 30, top, w, h)]];
    [self.panes addObject:[self paneNamed:@"wine" hue:5 frame:NSMakeRect(NSMidX(screen) - w / 2, top - 30, w, h)]];
    [self.panes addObject:[self paneNamed:@"forest" hue:165 frame:NSMakeRect(NSMaxX(screen) - w - 30, top - 60, w, h)]];
    self.last = CACurrentMediaTime();
    NSTimer *timer = [NSTimer timerWithTimeInterval:1.0 / 120.0 target:self selector:@selector(tick) userInfo:nil repeats:YES];
    [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
}
- (void)tick {
    CFTimeInterval now = CACurrentMediaTime();
    float dt = (float)(now - self.last);
    self.last = now;
    self.frames += 1;
    for (Pane *pane in self.panes) depth_frame(pane.secant.depth, dt);
    if (self.captureDir) [self script];
}
- (void)save:(Pane *)pane suffix:(NSString *)suffix {
    WindowCapture capture = (WindowCapture)dlsym(RTLD_DEFAULT, "CGWindowListCreateImage");
    // The on-screen composite around the window, not the window alone: a
    // single-window capture leaves out the blur of what is behind it.
    NSRect f = pane.window.frame;
    CGFloat primary = NSScreen.screens.firstObject.frame.size.height;
    CGRect bounds = CGRectInset(CGRectMake(f.origin.x, primary - NSMaxY(f), f.size.width, f.size.height), -60, -60);
    CGImageRef image = capture ? capture(bounds, 1 << 0 /* on screen only */, 0, 0) : NULL;
    if (!image) {
        fprintf(stderr, "depth: window %s could not be captured\n", pane.name.UTF8String);
        exit(2);
    }
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:image];
    NSString *path = [NSString stringWithFormat:@"%@/depth-%@-%@.png", self.captureDir, pane.name, suffix];
    [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:path atomically:YES];
    uint32_t stats[3] = {0};
    depth_stats(pane.secant.depth, stats);
    printf("depth: saved %s (%zux%zu); last frame %u passes, %u draws, %u instances\n", path.UTF8String,
           CGImageGetWidth(image), CGImageGetHeight(image), stats[0], stats[1], stats[2]);
    CGImageRelease(image);
}
// One window at a time, each at two places on the stage: same tint, different
// color, because the color comes from what is behind.
- (void)script {
    const NSInteger span = 70;
    NSInteger step = (self.frames - 1) / span, at = (self.frames - 1) % span;
    NSInteger index = step / 2, place = step % 2;
    if (index >= (NSInteger)self.panes.count) {
        for (Pane *pane in self.panes) depth_free(pane.secant.depth);
        exit(0);
    }
    Pane *pane = self.panes[index];
    if (at == 0) {
        NSRect screen = SecantScreenOr(self.screen).visibleFrame;
        NSRect f = pane.window.frame;
        f.origin.x = place == 0 ? NSMinX(screen) + 80 : NSMaxX(screen) - f.size.width - 80;
        f.origin.y = place == 0 ? NSMaxY(screen) - f.size.height - 70 : NSMinY(screen) + 70;
        for (Pane *other in self.panes) [other.window orderOut:nil];
        [pane.window setFrame:f display:YES];
        [pane.window orderFrontRegardless];
    }
    if (at == span - 1) [self save:pane suffix:place == 0 ? @"a" : @"b"];
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)app { return YES; }
@end

static NSInteger materialNamed(const char *name) {
    struct { const char *name; NSInteger value; } names[] = {
        {"hud", NSVisualEffectMaterialHUDWindow},     {"sidebar", NSVisualEffectMaterialSidebar},
        {"popover", NSVisualEffectMaterialPopover},   {"menu", NSVisualEffectMaterialMenu},
        {"window", NSVisualEffectMaterialWindowBackground},
        {"under-window", NSVisualEffectMaterialUnderWindowBackground},
        {"fullscreen", NSVisualEffectMaterialFullScreenUI},
    };
    for (size_t i = 0; i < sizeof(names) / sizeof(names[0]); i++)
        if (!strcmp(name, names[i].name)) return names[i].value;
    return atoi(name);
}

static uint32_t glassNamed(const char *name) {
    const char *names[] = {"system", "thin", "regular", "thick", "deep"};
    for (uint32_t i = 0; i < 5; i++)
        if (!strcmp(name, names[i])) return i;
    return (uint32_t)atoi(name);
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        Host *host = [Host new];
        BOOL onscreen = NO;
        host.cover = 0.62f;
        host.material = NSVisualEffectMaterialHUDWindow;
        for (int i = 1; i < argc; i++) {
            if (!strcmp(argv[i], "--cover") && i + 1 < argc) host.cover = (float)atof(argv[++i]);
            if (!strcmp(argv[i], "--material") && i + 1 < argc) host.material = materialNamed(argv[++i]);
            if (!strcmp(argv[i], "--glass") && i + 1 < argc) host.glass = glassNamed(argv[++i]);
            if (!strcmp(argv[i], "--seed") && i + 1 < argc) {
                float l = 0, s = 0, h = 0;
                if (sscanf(argv[++i], "%f,%f,%f", &l, &s, &h) == 3) {
                    host.seedL = l, host.seedS = s, host.seedHue = h, host.seedGiven = YES;
                } else {
                    fprintf(stderr, "depth: --seed wants L,S,hue, like 0.2,0.8,283\n");
                    return 64;
                }
            }
            if (!strcmp(argv[i], "--capture") && i + 1 < argc) host.captureDir = @(argv[++i]);
            if (!strcmp(argv[i], "--onscreen")) onscreen = YES;
        }
        NSApplication *app = [NSApplication sharedApplication];
        host.screen = SecantScriptScreen("depth", host.captureDir != nil, onscreen);
        [app setActivationPolicy:host.captureDir ? NSApplicationActivationPolicyAccessory : NSApplicationActivationPolicyRegular];
        app.delegate = host;
        if (!host.captureDir) [app activateIgnoringOtherApps:YES];
        [app run];
    }
    return 0;
}
