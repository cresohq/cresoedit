// Lets scripts/bench-macos.py use CresoEdit without anybody seeing it and without a display.
// The script compiles it and loads it with DYLD_INSERT_LIBRARIES.
//
// The app believes that its window is visible and has the keyboard, but the window is
// transparent, ignores the mouse, and never takes the focus. A timer stands in for the display,
// so it works while the screen is locked or asleep. The size and the scale are always the same.
//
// CRESO_BENCH_SOCKET: where to listen. Every line is a command, every command gets one line back.
// CRESO_BENCH_OPEN: files and folders to open at the start, one per line, as Finder would.
// CRESO_BENCH_SCALE: pixels per point, 2 without it.
// CRESO_BENCH_PICTURES=1: allows `picture`; it changes how much memory the window images need.

#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#include <objc/runtime.h>
#include <sys/socket.h>
#include <sys/sysctl.h>
#include <sys/un.h>

static const CGFloat WIDTH = 1440, HEIGHT = 900;
static CGFloat scale = 2;
static BOOL hidden, pictures;
static double first_image; // Milliseconds from the start of the process to its first image.
static long images, windows;
static NSWindow *main_window;
static CAMetalLayer *window_layer;
static char texture_key; // Of the texture a layer got last.

static double milliseconds_since_start(void) {
    struct kinfo_proc info;
    size_t size = sizeof info;
    int name[] = {CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()};
    struct timeval now, start;
    if (sysctl(name, 4, &info, &size, NULL, 0)) return -1;
    start = info.kp_proc.p_starttime;
    gettimeofday(&now, NULL);
    return (now.tv_sec - start.tv_sec) * 1e3 + (now.tv_usec - start.tv_usec) / 1e3;
}

// Replaces a method. Returns the one from before.
static IMP replace(Class class, SEL name, id block) {
    Method method = class_getInstanceMethod(class, name);
    if (!method) {
        fprintf(stderr, "bench driver: %s has no %s\n", class_getName(class), sel_getName(name));
        _exit(70);
    }
    IMP old = method_getImplementation(method), new = imp_implementationWithBlock(block);
    // The class itself may only inherit the method.
    if (!class_addMethod(class, name, new, method_getTypeEncoding(method)))
        method_setImplementation(method, new);
    return old;
}

// Stands in for the CADisplayLink of a view, which never fires while the display sleeps.
@interface BenchDisplayLink : NSObject
@property(nonatomic, getter=isPaused) BOOL paused;
@end

@implementation BenchDisplayLink {
    __weak id target;
    SEL selector;
    NSTimer *timer;
}
- (instancetype)initWithTarget:(id)aTarget selector:(SEL)aSelector {
    if ((self = [super init])) target = aTarget, selector = aSelector;
    return self;
}
- (void)addToRunLoop:(NSRunLoop *)loop forMode:(NSRunLoopMode)mode {
    [self update];
}
- (void)setPaused:(BOOL)paused {
    if (_paused == paused) return;
    _paused = paused;
    [self update];
}
- (void)update {
    [timer invalidate];
    timer = nil;
    if (_paused) return;
    __weak BenchDisplayLink *link = self;
    timer = [NSTimer timerWithTimeInterval:1 / 60.0 repeats:YES block:^(NSTimer *_) { [link fire]; }];
    [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
}
- (void)fire {
    id receiver = target;
    if (receiver) ((void (*)(id, SEL, id))[receiver methodForSelector:selector])(receiver, selector, self);
}
- (void)invalidate {
    self.paused = YES;
}
@end

// A wheel event knows its place on the screen only; the window is at a fixed place of its own.
@interface BenchScroll : NSEvent
@property(nonatomic) NSPoint place;
@property(nonatomic) CGFloat lines;
@end

@implementation BenchScroll
- (NSEventType)type { return NSEventTypeScrollWheel; }
- (NSPoint)locationInWindow { return self.place; }
- (CGFloat)scrollingDeltaX { return 0; }
- (CGFloat)scrollingDeltaY { return self.lines; }
- (BOOL)hasPreciseScrollingDeltas { return NO; }
- (NSEventPhase)phase { return NSEventPhaseNone; }
- (NSEventModifierFlags)modifierFlags { return 0; }
- (NSWindow *)window { return main_window; }
@end

static void show_window(NSWindow *window, void (^order)(void)) {
    window.alphaValue = 0;
    window.ignoresMouseEvents = YES;
    BOOL titled = (window.styleMask & NSWindowStyleMaskTitled) != 0;
    if (titled && !window.visible) windows++;
    if (!main_window && titled) {
        main_window = window;
        [window setFrame:NSMakeRect(0, 0, WIDTH, HEIGHT) display:NO];
    }
    order();
}

__attribute__((constructor)) static void start(void) {
    const char *path = getenv("CRESO_BENCH_SOCKET");
    if (!path) return;
    // Programs the app starts must not load this.
    unsetenv("DYLD_INSERT_LIBRARIES");
    NSString *socket_path = @(path);
    unsetenv("CRESO_BENCH_SOCKET");
    pictures = getenv("CRESO_BENCH_PICTURES") != NULL;
    if (getenv("CRESO_BENCH_SCALE")) scale = atof(getenv("CRESO_BENCH_SCALE"));

    if (getenv("CRESO_BENCH_OPEN")) {
        NSMutableArray<NSURL *> *urls = [NSMutableArray new];
        for (NSString *file in [@(getenv("CRESO_BENCH_OPEN")) componentsSeparatedByString:@"\n"])
            [urls addObject:[NSURL fileURLWithPath:file]];
        [NSNotificationCenter.defaultCenter
            addObserverForName:NSApplicationWillFinishLaunchingNotification object:nil queue:nil
                    usingBlock:^(NSNotification *_) {
            [NSApp.delegate application:NSApp openURLs:urls];
        }];
    }

    // Never in front, never in the Dock.
    __block IMP policy = replace(NSApplication.class, @selector(setActivationPolicy:),
                                 ^BOOL(id app, NSApplicationActivationPolicy wanted) {
        return ((BOOL(*)(id, SEL, NSInteger))policy)(app, @selector(setActivationPolicy:),
                                                     NSApplicationActivationPolicyAccessory);
    });
    replace(NSApplication.class, @selector(activateIgnoringOtherApps:), ^(id app, BOOL flag) {});
    if (@available(macOS 14, *)) replace(NSApplication.class, @selector(activate), ^(id app) {});

    __block IMP front = replace(NSWindow.class, @selector(orderFront:), ^(NSWindow *window, id sender) {
        show_window(window, ^{ ((void (*)(id, SEL, id))front)(window, @selector(orderFront:), sender); });
    });
    replace(NSWindow.class, @selector(makeKeyAndOrderFront:), ^(NSWindow *window, id sender) {
        [window orderFront:sender];
    });
    replace(NSWindow.class, @selector(isKeyWindow), ^BOOL(NSWindow *window) {
        return window == main_window;
    });
    replace(NSWindow.class, @selector(occlusionState), ^NSWindowOcclusionState(NSWindow *window) {
        return hidden ? 0 : NSWindowOcclusionStateVisible;
    });
    replace(NSWindow.class, @selector(backingScaleFactor), ^CGFloat(id window) { return scale; });
    replace(NSScreen.class, @selector(backingScaleFactor), ^CGFloat(id screen) { return scale; });
    // It keeps a window on its screen, whose size differs from Mac to Mac.
    replace(NSWindow.class, @selector(constrainFrameRect:toScreen:),
            ^NSRect(id window, NSRect frame, NSScreen *screen) { return frame; });
    if (@available(macOS 14, *))
        replace(NSView.class, @selector(displayLinkWithTarget:selector:), ^id(id view, id target, SEL selector) {
            return [[BenchDisplayLink alloc] initWithTarget:target selector:selector];
        });

    __block IMP next = replace(CAMetalLayer.class, @selector(nextDrawable), ^id(CAMetalLayer *layer) {
        if (pictures && layer.framebufferOnly) layer.framebufferOnly = NO;
        id<CAMetalDrawable> drawable = ((id(*)(id, SEL))next)(layer, @selector(nextDrawable));
        if (drawable) {
            if (!images++) first_image = milliseconds_since_start();
            if (pictures) {
                objc_setAssociatedObject(layer, &texture_key, drawable.texture, OBJC_ASSOCIATION_RETAIN);
                // A layer above the window is in no other yet when it is drawn.
                if (layer.superlayer && layer.opaque) window_layer = layer;
            }
        }
        return drawable;
    });

    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        extern void bench_serve(NSString *);
        bench_serve(socket_path);
    });
}

static NSPoint place(double x, double y) {
    return NSMakePoint(x, main_window.contentView.frame.size.height - y);
}

static void mouse(NSEventType type, double x, double y) {
    NSEvent *event = [NSEvent mouseEventWithType:type location:place(x, y) modifierFlags:0
                                       timestamp:NSProcessInfo.processInfo.systemUptime
                                    windowNumber:main_window.windowNumber context:nil eventNumber:0
                                      clickCount:type == NSEventTypeMouseMoved ? 0 : 1 pressure:0];
    NSView *view = main_window.contentView.subviews.firstObject ?: main_window.contentView;
    if (type == NSEventTypeMouseMoved) [view mouseMoved:event];
    else if (type == NSEventTypeLeftMouseDown) [view mouseDown:event];
    else [view mouseUp:event];
}

static void key(NSString *text, unsigned short code, NSEventModifierFlags flags) {
    NSView *view = main_window.contentView.subviews.firstObject ?: main_window.contentView;
    for (int up = 0; up < 2; up++) {
        NSEvent *event = [NSEvent keyEventWithType:up ? NSEventTypeKeyUp : NSEventTypeKeyDown
                                          location:NSZeroPoint modifierFlags:flags
                                         timestamp:NSProcessInfo.processInfo.systemUptime
                                      windowNumber:main_window.windowNumber context:nil characters:text
                       charactersIgnoringModifiers:text isARepeat:NO keyCode:code];
        if (up) [view keyUp:event];
        else if (!(flags & NSEventModifierFlagCommand) || ![view performKeyEquivalent:event])
            [view keyDown:event];
    }
}

// What a layer got last.
static CGImageRef layer_image(CAMetalLayer *layer) CF_RETURNS_RETAINED {
    id<MTLTexture> texture = objc_getAssociatedObject(layer, &texture_key);
    if (!texture) return NULL;
    NSUInteger width = texture.width, height = texture.height, row = width * 4;
    id<MTLBuffer> buffer = [texture.device newBufferWithLength:row * height
                                                       options:MTLResourceStorageModeShared];
    id<MTLCommandBuffer> commands = [[texture.device newCommandQueue] commandBuffer];
    id<MTLBlitCommandEncoder> blit = [commands blitCommandEncoder];
    [blit copyFromTexture:texture sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0)
               sourceSize:MTLSizeMake(width, height, 1) toBuffer:buffer destinationOffset:0
   destinationBytesPerRow:row destinationBytesPerImage:row * height];
    [blit endEncoding];
    [commands commit];
    [commands waitUntilCompleted];
    CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
    CGContextRef context = CGBitmapContextCreate(buffer.contents, width, height, 8, row, space,
        kCGImageAlphaNoneSkipFirst | kCGBitmapByteOrder32Little);
    CGImageRef image = CGBitmapContextCreateImage(context);
    CGContextRelease(context), CGColorSpaceRelease(space);
    return image;
}

// The window with the layers above it, as macOS puts them together.
static NSString *write_picture(NSString *path) {
    CGImageRef image = window_layer ? layer_image(window_layer) : NULL;
    if (!image) return @"error: no picture";
    size_t width = CGImageGetWidth(image), height = CGImageGetHeight(image);
    CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
    CGContextRef context = CGBitmapContextCreate(NULL, width, height, 8, width * 4, space,
        kCGImageAlphaNoneSkipFirst | kCGBitmapByteOrder32Little);
    CGContextSetInterpolationQuality(context, kCGInterpolationNone);
    CGContextDrawImage(context, CGRectMake(0, 0, width, height), image);
    CGImageRelease(image);
    CALayer *root = window_layer; // Of the whole window, where y counts from the bottom.
    while (root.superlayer) root = root.superlayer;
    CGRect whole = [window_layer convertRect:window_layer.bounds toLayer:root];
    for (CALayer *above in window_layer.sublayers) {
        if (above.hidden || ![above isKindOfClass:CAMetalLayer.class]) continue;
        CGImageRef part = layer_image((CAMetalLayer *)above);
        if (!part) continue;
        CGRect at = [above convertRect:above.bounds toLayer:root];
        CGFloat pixels = width / whole.size.width;
        CGContextDrawImage(context, CGRectMake((at.origin.x - whole.origin.x) * pixels,
            (at.origin.y - whole.origin.y) * pixels, at.size.width * pixels, at.size.height * pixels), part);
        CGImageRelease(part);
    }
    image = CGBitmapContextCreateImage(context);
    NSData *png = [[[NSBitmapImageRep alloc] initWithCGImage:image]
        representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    CGImageRelease(image), CGContextRelease(context), CGColorSpaceRelease(space);
    return [png writeToFile:path atomically:YES] ? @"ok" : @"error: cannot write the picture";
}

// On the main thread.
static NSString *run(NSString *line) {
    NSArray<NSString *> *part = [line componentsSeparatedByString:@" "];
    NSString *name = part[0];
    double x = part.count > 1 ? part[1].doubleValue : 0, y = part.count > 2 ? part[2].doubleValue : 0;
    if ([name isEqual:@"state"])
        return [NSString stringWithFormat:@"%ld %.1f %ld", main_window ? images : 0, first_image, windows];
    if (!main_window) return @"error: no window";
    if ([name isEqual:@"focus"])
        [main_window.delegate windowDidBecomeKey:[NSNotification notificationWithName:@"" object:main_window]];
    else if ([name isEqual:@"key"]) key([NSString stringWithFormat:@"%C", (unichar)x], (unsigned short)y,
                                        part.count > 3 ? (NSEventModifierFlags)part[3].longLongValue : 0);
    else if ([name isEqual:@"move"]) mouse(NSEventTypeMouseMoved, x, y);
    else if ([name isEqual:@"click"]) {
        mouse(NSEventTypeLeftMouseDown, x, y);
        mouse(NSEventTypeLeftMouseUp, x, y);
    } else if ([name isEqual:@"scroll"]) {
        BenchScroll *event = [BenchScroll new];
        event.place = place(x, y);
        event.lines = part[3].doubleValue;
        [(main_window.contentView.subviews.firstObject ?: main_window.contentView) scrollWheel:event];
    } else if ([name isEqual:@"hide"] || [name isEqual:@"show"]) {
        hidden = [name isEqual:@"hide"];
        [main_window.delegate windowDidChangeOcclusionState:
            [NSNotification notificationWithName:@"" object:main_window]];
    } else if ([name isEqual:@"picture"]) return write_picture([line substringFromIndex:8]);
    else return @"error: unknown command";
    return @"ok";
}

void bench_serve(NSString *path) {
    struct sockaddr_un address = {.sun_family = AF_UNIX};
    strlcpy(address.sun_path, path.fileSystemRepresentation, sizeof address.sun_path);
    int server = socket(AF_UNIX, SOCK_STREAM, 0);
    if (bind(server, (struct sockaddr *)&address, sizeof address) || listen(server, 1)) {
        perror("bench driver");
        _exit(70);
    }
    int client = accept(server, NULL, NULL);
    FILE *in = fdopen(client, "r"), *out = fdopen(dup(client), "w");
    char *line = NULL;
    size_t size = 0;
    ssize_t length;
    while ((length = getline(&line, &size, in)) > 0) {
        if (line[length - 1] == '\n') line[length - 1] = 0;
        NSString *command = @(line);
        __block NSString *answer;
        dispatch_sync(dispatch_get_main_queue(), ^{ answer = run(command); });
        fprintf(out, "%s\n", answer.UTF8String);
        fflush(out);
    }
    _exit(0); // The script is gone.
}
