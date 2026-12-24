// An off-screen display for scripted runs, so capture and test windows never
// open over the work on the real screen.
//
//   tools/vdisplay/build.sh
//   target/vdisplay --size 1728x1117 --hz 120 &      (prints one JSON line, then waits)
//   kill %1                                  (the display goes away)
//
// The display exists only while this process lives, and nothing is written
// to the system's saved display arrangement. It is placed diagonally off the
// bottom-right corner of the main display, touching it at one point only, so
// the pointer cannot wander onto it.
//
// CGVirtualDisplay is a private CoreGraphics API: the same one screen-sharing
// and display utilities use. If the system drops it, this exits 3 and says so.

#import <Cocoa/Cocoa.h>

@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(NSUInteger)width height:(NSUInteger)height refreshRate:(double)refreshRate;
@end

@interface CGVirtualDisplaySettings : NSObject
@property(nonatomic) unsigned int hiDPI;
@property(retain, nonatomic) NSArray *modes;
@end

@interface CGVirtualDisplayDescriptor : NSObject
@property(retain, nonatomic) dispatch_queue_t queue;
@property(retain, nonatomic) NSString *name;
@property(nonatomic) unsigned int maxPixelsWide;
@property(nonatomic) unsigned int maxPixelsHigh;
@property(nonatomic) CGSize sizeInMillimeters;
@property(nonatomic) unsigned int productID;
@property(nonatomic) unsigned int vendorID;
@property(nonatomic) unsigned int serialNum;
@property(copy, nonatomic) void (^terminationHandler)(id, id);
@end

@interface CGVirtualDisplay : NSObject
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@property(readonly, nonatomic) CGDirectDisplayID displayID;
@end

static void place(CGDirectDisplayID display) {
    CGRect main = CGDisplayBounds(CGMainDisplayID());
    CGDisplayConfigRef config;
    if (CGBeginDisplayConfiguration(&config) != kCGErrorSuccess) return;
    CGConfigureDisplayOrigin(config, display, (int32_t)CGRectGetMaxX(main), (int32_t)CGRectGetMaxY(main));
    // For this process's lifetime only: the user's saved arrangement is untouched.
    CGCompleteDisplayConfiguration(config, kCGConfigureForAppOnly);
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        NSUInteger width = 1728, height = 1117;
        BOOL hidpi = YES;
        int hz = 60;
        for (int i = 1; i < argc; i++) {
            if (!strcmp(argv[i], "--size") && i + 1 < argc) {
                unsigned w = 0, h = 0;
                if (sscanf(argv[++i], "%ux%u", &w, &h) == 2 && w >= 320 && h >= 240 && w <= 7680 && h <= 4320) {
                    width = w;
                    height = h;
                } else {
                    fprintf(stderr, "vdisplay: --size wants WIDTHxHEIGHT in points, e.g. 1728x1117\n");
                    return 2;
                }
            }
            if (!strcmp(argv[i], "--hz")) {
                if (++i >= argc || (strcmp(argv[i], "60") && strcmp(argv[i], "120"))) {
                    fprintf(stderr, "vdisplay: --hz wants 60 or 120\n");
                    return 2;
                }
                hz = atoi(argv[i]);
            } else if (!strcmp(argv[i], "--1x")) {
                hidpi = NO;
            }
        }
        if (!NSClassFromString(@"CGVirtualDisplay")) {
            fprintf(stderr, "vdisplay: this system has no CGVirtualDisplay; no off-screen display can be made\n");
            return 3;
        }
        // AppKit must be up for display reconfiguration to reach this process.
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];

        CGVirtualDisplayDescriptor *descriptor = [CGVirtualDisplayDescriptor new];
        descriptor.queue = dispatch_get_main_queue();
        descriptor.name = @"Secant Offscreen";
        descriptor.maxPixelsWide = (unsigned)(width * 2);
        descriptor.maxPixelsHigh = (unsigned)(height * 2);
        // About 110 points per inch, so the system offers a Retina mode.
        descriptor.sizeInMillimeters = CGSizeMake(width * 25.4 / 110.0, height * 25.4 / 110.0);
        descriptor.vendorID = 0x5EC0;
        descriptor.productID = 0x0001;
        descriptor.serialNum = 1;
        CGVirtualDisplay *display = [[CGVirtualDisplay alloc] initWithDescriptor:descriptor];
        CGVirtualDisplaySettings *settings = [CGVirtualDisplaySettings new];
        settings.hiDPI = hidpi ? 1 : 0;
        settings.modes = @[ [[CGVirtualDisplayMode alloc] initWithWidth:width height:height refreshRate:hz] ];
        if (!display || ![display applySettings:settings]) {
            fprintf(stderr, "vdisplay: the system refused to create the display\n");
            return 3;
        }
        CGDirectDisplayID displayID = display.displayID;

        // The system places a new display itself a moment later; place ours
        // after that, and again whenever the arrangement changes.
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.6 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            place(displayID);
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.4 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
                CGRect b = CGDisplayBounds(displayID);
                size_t pixels = CGDisplayPixelsWide(displayID);
                CGDisplayModeRef mode = CGDisplayCopyDisplayMode(displayID);
                double scale = mode ? (double)CGDisplayModeGetPixelWidth(mode) / MAX(1.0, (double)CGDisplayModeGetWidth(mode)) : 1;
                double refresh = mode ? CGDisplayModeGetRefreshRate(mode) : 0;
                if (mode) CGDisplayModeRelease(mode);
                // Global coordinates, top-left origin, in points: what
                // CGWindowList uses.
                printf("{\"display\":%u,\"x\":%.0f,\"y\":%.0f,\"width\":%.0f,\"height\":%.0f,\"scale\":%.0f,\"pixels_wide\":%zu,\"hz\":%.3f,\"pid\":%d}\n",
                       displayID, b.origin.x, b.origin.y, b.size.width, b.size.height, scale, pixels, refresh, getpid());
                fflush(stdout);
            });
        });

        signal(SIGTERM, SIG_DFL);
        signal(SIGINT, SIG_DFL);
        [NSApp run];
        (void)display;
    }
    return 0;
}
