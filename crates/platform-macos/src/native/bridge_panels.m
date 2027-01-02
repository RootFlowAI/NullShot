#import "bridge_internal.h"

static NSRunningApplication *gPreviousFrontApp = nil;
static uint64_t gFocusSessionGen = 0;

void ns_save_previous_front_app(void) {
    gFocusSessionGen++;
    // Hide any lingering stale capture overlay windows AND any open background Hub/Config window
    // synchronously BEFORE NullShot activates so AppKit can NEVER yank Hub in front of the user's app!
    if ([NSThread isMainThread]) {
        for (NSWindow *win in [NSApp windows]) {
            if ((win.styleMask & NSWindowStyleMaskTitled) == 0 &&
                [win.title isEqualToString:@"NullShot Capture"] &&
                win.isVisible) {
                [win orderOut:nil];
            } else if ((win.styleMask & NSWindowStyleMaskTitled) != 0 && win.isVisible) {
                [win orderOut:nil];
            }
        }
    }
    NSRunningApplication *front = [[NSWorkspace sharedWorkspace] frontmostApplication];
    if (front && front.processIdentifier != getpid()) {
        gPreviousFrontApp = front;
    } else if (gPreviousFrontApp && gPreviousFrontApp.isTerminated) {
        gPreviousFrontApp = nil;
    }
    // Note: if front IS NullShot (e.g. rapid re-capture or post-scroll editor), keep the last
    // valid external gPreviousFrontApp so closing the overlay STILL hands focus cleanly back!
}

void ns_restore_previous_front_app(void) {
    NSRunningApplication *prev = gPreviousFrontApp;
    uint64_t myGen = gFocusSessionGen;
    if (!prev || prev.isTerminated) {
        return;
    }

    // Run synchronously on main thread BEFORE winit closes captureWin!
    // Ensure any Hub window stays ordered out so AppKit can NEVER promote Hub during handoff!
    void (^beginRestore)(void) = ^{
        if (gFocusSessionGen != myGen || prev.isTerminated) return;
        for (NSWindow *win in [NSApp windows]) {
            if ((win.styleMask & NSWindowStyleMaskTitled) != 0 && win.isVisible) {
                [win orderOut:nil];
            }
        }
        [prev activateWithOptions:NSApplicationActivateIgnoringOtherApps];
    };

    if ([NSThread isMainThread]) {
        beginRestore();
    } else {
        dispatch_async(dispatch_get_main_queue(), beginRestore);
    }

    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(80 * NSEC_PER_MSEC)),
                   dispatch_get_main_queue(), ^{
        if (gFocusSessionGen == myGen && !prev.isTerminated) {
            for (NSWindow *win in [NSApp windows]) {
                if ((win.styleMask & NSWindowStyleMaskTitled) != 0 && win.isVisible) {
                    [win orderOut:nil];
                }
            }
            [prev activateWithOptions:NSApplicationActivateIgnoringOtherApps];
        }
    });
}

static void ns_enhance_overlay_windows_impl(uint32_t display_id, uint64_t expected_gen, int retries_left) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (expected_gen != 0 && expected_gen != gFocusSessionGen) {
            return;
        }
        NSWindow *captureWin = nil;
        NSWindow *hudWin = nil;
        NSWindow *frameWin = nil;
        NSMutableArray<NSWindow *> *titledWins = [NSMutableArray array];
        NSScreen *targetScr = nil;
        if (display_id != 0) {
            for (NSScreen *s in [NSScreen screens]) {
                NSNumber *num = s.deviceDescription[@"NSScreenNumber"];
                if (num && [num unsignedIntValue] == display_id) {
                    targetScr = s;
                    break;
                }
            }
        }
        for (NSWindow *win in [NSApp windows]) {
            if ((win.styleMask & NSWindowStyleMaskTitled) == 0) {
                if (!win.isVisible) {
                    // NEVER touch or resurrect hidden/closing stale overlay windows!
                    continue;
                }
                win.opaque = NO;
                win.backgroundColor = [NSColor clearColor];
                win.hasShadow = NO;
                win.hidesOnDeactivate = NO;
                win.canHide = NO;
                win.collectionBehavior |=
                    NSWindowCollectionBehaviorCanJoinAllSpaces |
                    NSWindowCollectionBehaviorFullScreenAuxiliary |
                    NSWindowCollectionBehaviorStationary;
                if ([win.title isEqualToString:@"NullShot Capture"]) {
                    captureWin = win;
                    win.ignoresMouseEvents = NO;
                    // Place above macOS menu bar & Dock so (0, 0) matches target display (0, 0) with 0px offset!
                    win.level = NSScreenSaverWindowLevel;
                    NSScreen *scr = targetScr ?: (win.screen ?: [NSScreen screens].firstObject);
                    if (scr && !NSEqualRects(win.frame, scr.frame)) {
                        [win setFrame:scr.frame display:YES];
                    }
                } else if ([win.title isEqualToString:@"NullShot Record Frame"]) {
                    // Click-through red recording border: 100% visible to user, 100% invisible to ScreenCaptureKit!
                    win.ignoresMouseEvents = YES;
                    win.level = NSScreenSaverWindowLevel + 1;
                    frameWin = win;
                } else if ([win.title isEqualToString:@"NullShot 录屏中"] ||
                           [win.title isEqualToString:@"NullShot 滚动截图"]) {
                    // Strictly ABOVE both fullscreen apps AND the red recording frame, never hides on deactivate!
                    win.ignoresMouseEvents = NO;
                    win.level = NSScreenSaverWindowLevel + 2;
                    hudWin = win;
                } else {
                    // Preserve explicit click-through state for pinned windows!
                    if (![win.title hasPrefix:@"NullShot Pin #"]) {
                        win.ignoresMouseEvents = NO;
                    }
                }
            } else if ((win.styleMask & NSWindowStyleMaskTitled) != 0) {
                win.opaque = YES;
                if (win.isVisible) {
                    [titledWins addObject:win];
                }
            }
        }
        // Order recording frame first, then HUD strictly on top without stealing focus from target app!
        if (frameWin && frameWin.isVisible) {
            [frameWin orderFrontRegardless];
        }
        if (hudWin && hudWin.isVisible) {
            [hudWin orderFrontRegardless];
        }
        if (captureWin && captureWin.isVisible) {
            // Order out ANY background Hub/Config window BEFORE activating NullShot so AppKit
            // can NEVER yank Hub in front of the user's active app or flash it on capture exit!
            for (NSWindow *tw in titledWins) {
                [tw orderOut:nil];
            }
            [NSApp activateIgnoringOtherApps:YES];
            [captureWin makeKeyAndOrderFront:nil];
        } else if (display_id != 0 && retries_left > 0) {
            // winit creates the new NSWindow asynchronously on the first viewport paint; retry once on next frame.
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(20 * NSEC_PER_MSEC)),
                           dispatch_get_main_queue(), ^{
                ns_enhance_overlay_windows_impl(display_id, expected_gen, retries_left - 1);
            });
        }
    });
}

void ns_enhance_overlay_windows_for_display(uint32_t display_id) {
    uint64_t gen = gFocusSessionGen;
    ns_enhance_overlay_windows_impl(display_id, gen, 2);
}

void ns_enhance_overlay_windows(void) {
    ns_enhance_overlay_windows_impl(0, 0, 0);
}

void ns_activate_app(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [NSApp activateIgnoringOtherApps:YES];
    });
}

static BOOL gHubWantsDockIcon = YES;
static BOOL gRecDonePromotedDock = NO;
static __weak NSWindow *gRecDoneActiveWindow = nil;

static void ns_restore_dock_policy_after_editor_close(void) {
    if (gRecDonePromotedDock && !gHubWantsDockIcon && !gRecDoneActiveWindow) {
        gRecDonePromotedDock = NO;
        if ([NSApp activationPolicy] != NSApplicationActivationPolicyAccessory) {
            [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        }
    }
}

static void ns_bring_main_windows_front(void) {
    [NSApp unhide:nil];
    [NSApp activateIgnoringOtherApps:YES];
    for (NSWindow *win in [NSApp windows]) {
        if ((win.styleMask & NSWindowStyleMaskTitled) != 0 &&
            ![win.title isEqualToString:@"NullShot Recording Editor"]) {
            win.alphaValue = 1.0;
            [win deminiaturize:nil];
            [win makeKeyAndOrderFront:nil];
        }
    }
    NSWindow *recWin = gRecDoneActiveWindow;
    if (recWin) {
        recWin.alphaValue = 1.0;
        [recWin deminiaturize:nil];
        [recWin makeKeyAndOrderFront:nil];
    }
}

void ns_set_dock_icon_visible(bool visible) {
    dispatch_async(dispatch_get_main_queue(), ^{
        gHubWantsDockIcon = visible ? YES : NO;
        // If the Recording Editor window is currently open, keep NullShot in Dock & Cmd+Tab
        // so the user can always switch back to it after switching to another app!
        if (!visible && gRecDoneActiveWindow != nil) {
            gRecDonePromotedDock = YES;
            return;
        }
        NSApplicationActivationPolicy target = visible
            ? NSApplicationActivationPolicyRegular
            : NSApplicationActivationPolicyAccessory;
        BOOL policyChanged = ([NSApp activationPolicy] != target);
        if (policyChanged) {
            [NSApp setActivationPolicy:target];
        }
        if (visible) {
            if (policyChanged) {
                // Promoting Accessory -> Regular needs one runloop tick before activation takes reliably.
                dispatch_async(dispatch_get_main_queue(), ^{
                    ns_bring_main_windows_front();
                });
            } else {
                ns_bring_main_windows_front();
            }
        }
    });
}

void ns_show_main_window(void) {
    ns_set_dock_icon_visible(true);
}

static void (*gReopenCallback)(void) = NULL;

@interface NullShotReopenHandler : NSObject
- (void)handleReopenEvent:(NSAppleEventDescriptor *)event withReplyEvent:(NSAppleEventDescriptor *)replyEvent;
@end

@implementation NullShotReopenHandler
- (void)handleReopenEvent:(NSAppleEventDescriptor *)event withReplyEvent:(NSAppleEventDescriptor *)replyEvent {
    (void)event;
    (void)replyEvent;
    NSWindow *recWin = gRecDoneActiveWindow;
    if (recWin && !gHubWantsDockIcon) {
        [NSApp unhide:nil];
        [NSApp activateIgnoringOtherApps:YES];
        recWin.alphaValue = 1.0;
        [recWin deminiaturize:nil];
        [recWin makeKeyAndOrderFront:nil];
        return;
    }
    ns_show_main_window();
    if (gReopenCallback) {
        gReopenCallback();
    }
}
@end

static NullShotReopenHandler *gReopenHandler = nil;

void ns_register_reopen_callback(void (*cb)(void)) {
    gReopenCallback = cb;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gReopenHandler) {
            gReopenHandler = [[NullShotReopenHandler alloc] init];
            [[NSAppleEventManager sharedAppleEventManager]
                setEventHandler:gReopenHandler
                    andSelector:@selector(handleReopenEvent:withReplyEvent:)
                  forEventClass:kCoreEventClass
                     andEventID:kAEReopenApplication];
        }
    });
}

// ── Native Non-Activating NSPanel Recording HUD + Click-Through Red Viewfinder Frame ─────────
// Using native AppKit NSPanel (NSWindowStyleMaskNonactivatingPanel + floatingPanel +
// hidesOnDeactivate = NO + CGShieldingWindowLevel) guarantees the recording bar NEVER disappears
// when clicking ANY other app or fullscreen video, can NEVER be accidentally resized, and handles
// single-click Pause/Stop without stealing focus!

@interface NullShotNonActivatingPanel : NSPanel
@end

@implementation NullShotNonActivatingPanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface NullShotHudButton : NSButton
@end

@implementation NullShotHudButton
- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    (void)event;
    return YES;
}
@end

typedef NS_ENUM(NSInteger, NullShotBtnStyle) {
    NullShotBtnStyleSecondary = 0,
    NullShotBtnStylePrimary = 1,
    NullShotBtnStyleDangerSolid = 2,
    NullShotBtnStyleDangerTint = 3,
    NullShotBtnStyleAccentTint = 4,
    NullShotBtnStyleGhost = 5,
    NullShotBtnStyleSuccessSolid = 6,
};

typedef NS_ENUM(NSInteger, NullShotBtnIcon) {
    NullShotBtnIconNone = 0,
    NullShotBtnIconPlay = 1,
    NullShotBtnIconPause = 2,
    NullShotBtnIconStop = 3,
    NullShotBtnIconCopy = 4,
    NullShotBtnIconSave = 5,
    NullShotBtnIconFinder = 6,
    NullShotBtnIconTrash = 7,
    NullShotBtnIconReset = 8,
    NullShotBtnIconTrim = 9,
    NullShotBtnIconMaximize = 10,
    NullShotBtnIconRestore = 11,
    NullShotBtnIconClose = 12,
};

@interface NullShotUnifiedButton : NSButton
@property (nonatomic, assign) NullShotBtnStyle btnStyle;
@property (nonatomic, assign) NullShotBtnIcon btnIcon;
@property (nonatomic, copy) NSString *btnLabel;
@property (nonatomic, assign) BOOL darkMode;
@property (nonatomic, assign) CGFloat radius;
@property (nonatomic, assign) BOOL isHovered;
@property (nonatomic, assign) BOOL isPressed;
@end

@implementation NullShotUnifiedButton

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.bordered = NO;
        self.title = @"";
        self.radius = 7.0;
    }
    return self;
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }
- (BOOL)mouseDownCanMoveWindow { return NO; }

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    for (NSTrackingArea *ta in [self.trackingAreas copy]) {
        [self removeTrackingArea:ta];
    }
    NSTrackingArea *area = [[NSTrackingArea alloc]
        initWithRect:self.bounds
             options:(NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect)
               owner:self
            userInfo:nil];
    [self addTrackingArea:area];
}

- (void)mouseEntered:(NSEvent *)event {
    (void)event;
    self.isHovered = YES;
    [self setNeedsDisplay:YES];
}

- (void)mouseExited:(NSEvent *)event {
    (void)event;
    self.isHovered = NO;
    self.isPressed = NO;
    [self setNeedsDisplay:YES];
}

- (void)mouseDown:(NSEvent *)event {
    if (!self.enabled) return;
    self.isPressed = YES;
    [self setNeedsDisplay:YES];
    [super mouseDown:event];
    self.isPressed = NO;
    [self setNeedsDisplay:YES];
}

- (void)drawVectorIcon:(NullShotBtnIcon)icon inRect:(NSRect)r color:(NSColor *)col {
    if (icon == NullShotBtnIconNone) return;
    CGFloat cx = NSMidX(r), cy = NSMidY(r);
    [NSGraphicsContext saveGraphicsState];
    // NSButton is flipped (+Y downward) by default in AppKit, while all vector icon paths
    // below use standard +Y upward math; mirror vertically around `cy` when flipped.
    if (self.isFlipped) {
        NSAffineTransform *flip = [NSAffineTransform transform];
        [flip translateXBy:0.0 yBy:2.0 * cy];
        [flip scaleXBy:1.0 yBy:-1.0];
        [flip concat];
    }
    [col setStroke];
    [col setFill];
    NSBezierPath *p = [NSBezierPath bezierPath];
    p.lineWidth = 1.45;
    p.lineCapStyle = NSLineCapStyleRound;
    p.lineJoinStyle = NSLineJoinStyleRound;

    switch (icon) {
        case NullShotBtnIconPlay: {
            [p moveToPoint:NSMakePoint(cx - 3.2, cy - 4.8)];
            [p lineToPoint:NSMakePoint(cx + 5.0, cy)];
            [p lineToPoint:NSMakePoint(cx - 3.2, cy + 4.8)];
            [p closePath];
            [p fill];
            break;
        }
        case NullShotBtnIconPause: {
            [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(cx - 4.2, cy - 4.6, 2.8, 9.2) xRadius:1.1 yRadius:1.1] fill];
            [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(cx + 1.4, cy - 4.6, 2.8, 9.2) xRadius:1.1 yRadius:1.1] fill];
            break;
        }
        case NullShotBtnIconStop: {
            [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(cx - 4.0, cy - 4.0, 8.0, 8.0) xRadius:1.8 yRadius:1.8] fill];
            break;
        }
        case NullShotBtnIconCopy: {
            NSBezierPath *back = [NSBezierPath bezierPathWithRoundedRect:NSMakeRect(cx - 4.5, cy - 2.2, 6.6, 7.2) xRadius:1.4 yRadius:1.4];
            back.lineWidth = 1.35;
            [back stroke];
            NSBezierPath *front = [NSBezierPath bezierPathWithRoundedRect:NSMakeRect(cx - 1.8, cy - 5.0, 6.6, 7.2) xRadius:1.4 yRadius:1.4];
            front.lineWidth = 1.35;
            [front stroke];
            break;
        }
        case NullShotBtnIconSave: {
            [p moveToPoint:NSMakePoint(cx, cy + 4.8)];
            [p lineToPoint:NSMakePoint(cx, cy - 1.8)];
            [p moveToPoint:NSMakePoint(cx - 2.8, cy + 0.6)];
            [p lineToPoint:NSMakePoint(cx, cy - 2.2)];
            [p lineToPoint:NSMakePoint(cx + 2.8, cy + 0.6)];
            [p moveToPoint:NSMakePoint(cx - 4.8, cy - 2.4)];
            [p lineToPoint:NSMakePoint(cx - 4.8, cy - 4.6)];
            [p lineToPoint:NSMakePoint(cx + 4.8, cy - 4.6)];
            [p lineToPoint:NSMakePoint(cx + 4.8, cy - 2.4)];
            [p stroke];
            break;
        }
        case NullShotBtnIconFinder: {
            [p moveToPoint:NSMakePoint(cx - 5.2, cy - 3.8)];
            [p lineToPoint:NSMakePoint(cx - 5.2, cy + 3.6)];
            [p lineToPoint:NSMakePoint(cx - 1.2, cy + 3.6)];
            [p lineToPoint:NSMakePoint(cx + 0.4, cy + 2.0)];
            [p lineToPoint:NSMakePoint(cx + 5.2, cy + 2.0)];
            [p lineToPoint:NSMakePoint(cx + 5.2, cy - 3.8)];
            [p closePath];
            [p stroke];
            break;
        }
        case NullShotBtnIconTrash: {
            [p moveToPoint:NSMakePoint(cx - 4.8, cy + 3.4)];
            [p lineToPoint:NSMakePoint(cx + 4.8, cy + 3.4)];
            [p moveToPoint:NSMakePoint(cx - 2.0, cy + 3.4)];
            [p lineToPoint:NSMakePoint(cx - 1.6, cy + 5.0)];
            [p lineToPoint:NSMakePoint(cx + 1.6, cy + 5.0)];
            [p lineToPoint:NSMakePoint(cx + 2.0, cy + 3.4)];
            [p moveToPoint:NSMakePoint(cx - 3.6, cy + 3.2)];
            [p lineToPoint:NSMakePoint(cx - 3.0, cy - 4.8)];
            [p lineToPoint:NSMakePoint(cx + 3.0, cy - 4.8)];
            [p lineToPoint:NSMakePoint(cx + 3.6, cy + 3.2)];
            [p stroke];
            break;
        }
        case NullShotBtnIconReset: {
            [p appendBezierPathWithArcWithCenter:NSMakePoint(cx, cy) radius:4.4 startAngle:20 endAngle:315 clockwise:NO];
            [p moveToPoint:NSMakePoint(cx + 2.6, cy + 4.6)];
            [p lineToPoint:NSMakePoint(cx + 4.5, cy + 1.4)];
            [p lineToPoint:NSMakePoint(cx + 1.2, cy + 1.2)];
            [p stroke];
            break;
        }
        case NullShotBtnIconTrim: {
            [p moveToPoint:NSMakePoint(cx - 2.2, cy + 4.6)];
            [p lineToPoint:NSMakePoint(cx - 4.6, cy + 4.6)];
            [p lineToPoint:NSMakePoint(cx - 4.6, cy - 4.6)];
            [p lineToPoint:NSMakePoint(cx - 2.2, cy - 4.6)];
            [p moveToPoint:NSMakePoint(cx + 2.2, cy + 4.6)];
            [p lineToPoint:NSMakePoint(cx + 4.6, cy + 4.6)];
            [p lineToPoint:NSMakePoint(cx + 4.6, cy - 4.6)];
            [p lineToPoint:NSMakePoint(cx + 2.2, cy - 4.6)];
            [p moveToPoint:NSMakePoint(cx, cy + 3.6)];
            [p lineToPoint:NSMakePoint(cx, cy - 3.6)];
            [p stroke];
            break;
        }
        case NullShotBtnIconMaximize: {
            [p moveToPoint:NSMakePoint(cx - 4.4, cy + 0.8)];
            [p lineToPoint:NSMakePoint(cx - 4.4, cy + 4.4)];
            [p lineToPoint:NSMakePoint(cx - 0.8, cy + 4.4)];
            [p moveToPoint:NSMakePoint(cx - 4.2, cy + 4.2)];
            [p lineToPoint:NSMakePoint(cx - 0.8, cy + 0.8)];
            [p moveToPoint:NSMakePoint(cx + 4.4, cy - 0.8)];
            [p lineToPoint:NSMakePoint(cx + 4.4, cy - 4.4)];
            [p lineToPoint:NSMakePoint(cx + 0.8, cy - 4.4)];
            [p moveToPoint:NSMakePoint(cx + 4.2, cy - 4.2)];
            [p lineToPoint:NSMakePoint(cx + 0.8, cy - 0.8)];
            [p stroke];
            break;
        }
        case NullShotBtnIconRestore: {
            [p moveToPoint:NSMakePoint(cx - 0.8, cy + 4.2)];
            [p lineToPoint:NSMakePoint(cx - 0.8, cy + 0.8)];
            [p lineToPoint:NSMakePoint(cx - 4.2, cy + 0.8)];
            [p moveToPoint:NSMakePoint(cx - 4.4, cy + 4.4)];
            [p lineToPoint:NSMakePoint(cx - 1.0, cy + 1.0)];
            [p moveToPoint:NSMakePoint(cx + 0.8, cy - 4.2)];
            [p lineToPoint:NSMakePoint(cx + 0.8, cy - 0.8)];
            [p lineToPoint:NSMakePoint(cx + 4.2, cy - 0.8)];
            [p moveToPoint:NSMakePoint(cx + 4.4, cy - 4.4)];
            [p lineToPoint:NSMakePoint(cx + 1.0, cy - 1.0)];
            [p stroke];
            break;
        }
        case NullShotBtnIconClose: {
            [p moveToPoint:NSMakePoint(cx - 3.8, cy - 3.8)];
            [p lineToPoint:NSMakePoint(cx + 3.8, cy + 3.8)];
            [p moveToPoint:NSMakePoint(cx + 3.8, cy - 3.8)];
            [p lineToPoint:NSMakePoint(cx - 3.8, cy + 3.8)];
            [p stroke];
            break;
        }
        default: break;
    }
    [NSGraphicsContext restoreGraphicsState];
}

- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    BOOL dark = self.darkMode;
    BOOL hov = self.enabled && self.isHovered;
    BOOL prs = self.enabled && self.isPressed;
    CGFloat alphaScale = self.enabled ? 1.0 : 0.42;

    NSColor *accentBlue = dark
        ? [NSColor colorWithSRGBRed:10.0/255.0 green:132.0/255.0 blue:255.0/255.0 alpha:1.0]
        : [NSColor colorWithSRGBRed:0.0/255.0 green:122.0/255.0 blue:255.0/255.0 alpha:1.0];
    NSColor *appleRed = dark
        ? [NSColor colorWithSRGBRed:255.0/255.0 green:69.0/255.0 blue:58.0/255.0 alpha:1.0]
        : [NSColor colorWithSRGBRed:235.0/255.0 green:64.0/255.0 blue:52.0/255.0 alpha:1.0];
    NSColor *appleGreen = dark
        ? [NSColor colorWithSRGBRed:48.0/255.0 green:209.0/255.0 blue:88.0/255.0 alpha:1.0]
        : [NSColor colorWithSRGBRed:40.0/255.0 green:184.0/255.0 blue:88.0/255.0 alpha:1.0];
    NSColor *txtPrimary = dark
        ? [NSColor colorWithSRGBRed:245.0/255.0 green:245.0/255.0 blue:247.0/255.0 alpha:1.0]
        : [NSColor colorWithSRGBRed:28.0/255.0 green:28.0/255.0 blue:30.0/255.0 alpha:1.0];
    NSColor *txtSecondary = dark
        ? [NSColor colorWithSRGBRed:161.0/255.0 green:161.0/255.0 blue:166.0/255.0 alpha:1.0]
        : [NSColor colorWithSRGBRed:99.0/255.0 green:99.0/255.0 blue:104.0/255.0 alpha:1.0];

    NSColor *bgCol = nil;
    NSColor *borderCol = nil;
    NSColor *fgCol = txtPrimary;
    NSFontWeight weight = NSFontWeightMedium;

    switch (self.btnStyle) {
        case NullShotBtnStylePrimary: {
            bgCol = prs ? [accentBlue blendedColorWithFraction:0.20 ofColor:[NSColor blackColor]]
                        : (hov ? [accentBlue blendedColorWithFraction:0.08 ofColor:[NSColor blackColor]] : accentBlue);
            fgCol = [NSColor whiteColor];
            weight = NSFontWeightSemibold;
            break;
        }
        case NullShotBtnStyleDangerSolid: {
            bgCol = prs ? [appleRed blendedColorWithFraction:0.20 ofColor:[NSColor blackColor]]
                        : (hov ? [appleRed blendedColorWithFraction:0.08 ofColor:[NSColor blackColor]] : appleRed);
            fgCol = [NSColor whiteColor];
            weight = NSFontWeightSemibold;
            break;
        }
        case NullShotBtnStyleSuccessSolid: {
            bgCol = appleGreen;
            fgCol = [NSColor whiteColor];
            weight = NSFontWeightSemibold;
            break;
        }
        case NullShotBtnStyleDangerTint: {
            CGFloat a = prs ? 0.24 : (hov ? 0.18 : 0.11);
            bgCol = [appleRed colorWithAlphaComponent:a];
            fgCol = appleRed;
            break;
        }
        case NullShotBtnStyleAccentTint: {
            CGFloat a = prs ? 0.24 : (hov ? 0.18 : 0.12);
            bgCol = [accentBlue colorWithAlphaComponent:a];
            borderCol = [accentBlue colorWithAlphaComponent:0.42];
            fgCol = accentBlue;
            break;
        }
        case NullShotBtnStyleGhost: {
            if (prs) {
                bgCol = dark ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.14] : [NSColor colorWithCalibratedWhite:0.0 alpha:0.10];
            } else if (hov) {
                bgCol = dark ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.09] : [NSColor colorWithCalibratedWhite:0.0 alpha:0.06];
            }
            fgCol = hov ? txtPrimary : txtSecondary;
            break;
        }
        case NullShotBtnStyleSecondary:
        default: {
            if (dark) {
                bgCol = prs ? [NSColor colorWithSRGBRed:58.0/255.0 green:58.0/255.0 blue:62.0/255.0 alpha:1.0]
                            : (hov ? [NSColor colorWithSRGBRed:50.0/255.0 green:50.0/255.0 blue:54.0/255.0 alpha:1.0]
                                   : [NSColor colorWithSRGBRed:42.0/255.0 green:42.0/255.0 blue:46.0/255.0 alpha:1.0]);
                borderCol = [NSColor colorWithSRGBRed:60.0/255.0 green:60.0/255.0 blue:66.0/255.0 alpha:1.0];
            } else {
                bgCol = prs ? [NSColor colorWithSRGBRed:232.0/255.0 green:233.0/255.0 blue:238.0/255.0 alpha:1.0]
                            : (hov ? [NSColor colorWithSRGBRed:242.0/255.0 green:243.0/255.0 blue:246.0/255.0 alpha:1.0]
                                   : [NSColor whiteColor]);
                borderCol = [NSColor colorWithSRGBRed:222.0/255.0 green:224.0/255.0 blue:230.0/255.0 alpha:1.0];
            }
            fgCol = txtPrimary;
            break;
        }
    }

    NSRect b = NSInsetRect(self.bounds, 0.5, 0.5);
    NSBezierPath *bgPath = [NSBezierPath bezierPathWithRoundedRect:b xRadius:self.radius yRadius:self.radius];
    if (bgCol) {
        [[bgCol colorWithAlphaComponent:bgCol.alphaComponent * alphaScale] setFill];
        [bgPath fill];
    }
    if (borderCol) {
        [[borderCol colorWithAlphaComponent:borderCol.alphaComponent * alphaScale] setStroke];
        bgPath.lineWidth = 0.85;
        [bgPath stroke];
    }

    NSColor *drawFg = [fgCol colorWithAlphaComponent:fgCol.alphaComponent * alphaScale];
    BOOL hasIcon = (self.btnIcon != NullShotBtnIconNone);
    BOOL hasText = (self.btnLabel.length > 0);
    NSDictionary *attrs = @{
        NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:weight],
        NSForegroundColorAttributeName: drawFg,
    };
    NSSize textSz = hasText ? [self.btnLabel sizeWithAttributes:attrs] : NSZeroSize;
    CGFloat iconW = hasIcon ? 14.0 : 0.0;
    CGFloat gap = (hasIcon && hasText) ? 5.0 : 0.0;
    CGFloat totalW = iconW + gap + textSz.width;
    CGFloat startX = floor(NSMidX(self.bounds) - totalW * 0.5);

    if (hasIcon) {
        NSRect iconR = NSMakeRect(startX, floor(NSMidY(self.bounds) - 7.0), 14.0, 14.0);
        [self drawVectorIcon:self.btnIcon inRect:iconR color:drawFg];
    }
    if (hasText) {
        CGFloat tx = startX + iconW + gap;
        CGFloat ty = floor(NSMidY(self.bounds) - textSz.height * 0.5);
        [self.btnLabel drawAtPoint:NSMakePoint(tx, ty) withAttributes:attrs];
    }
}

@end

@interface NullShotSegmentedControl : NSView
@property (nonatomic, copy) NSArray<NSString *> *labels;
@property (nonatomic, assign) NSInteger selectedSegment;
@property (nonatomic, assign) NSInteger hoveredSegment;
@property (nonatomic, assign) BOOL darkMode;
@property (nonatomic, copy) void (^onChanged)(NSInteger idx);
@end

@implementation NullShotSegmentedControl

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.hoveredSegment = -1;
    }
    return self;
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }
- (BOOL)mouseDownCanMoveWindow { return NO; }

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    for (NSTrackingArea *ta in [self.trackingAreas copy]) {
        [self removeTrackingArea:ta];
    }
    NSTrackingArea *area = [[NSTrackingArea alloc]
        initWithRect:self.bounds
             options:(NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved | NSTrackingActiveAlways | NSTrackingInVisibleRect)
               owner:self
            userInfo:nil];
    [self addTrackingArea:area];
}

- (NSInteger)segmentAtPoint:(NSPoint)pt {
    NSUInteger n = self.labels.count;
    if (n == 0) return -1;
    CGFloat innerW = MAX(1.0, self.bounds.size.width - 5.0);
    CGFloat cellW = innerW / (CGFloat)n;
    NSInteger idx = (NSInteger)floor((pt.x - 2.5) / cellW);
    if (idx < 0 || idx >= (NSInteger)n) return -1;
    return idx;
}

- (void)mouseMoved:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    NSInteger idx = [self segmentAtPoint:pt];
    if (idx != self.hoveredSegment) {
        self.hoveredSegment = idx;
        [self setNeedsDisplay:YES];
    }
}

- (void)mouseExited:(NSEvent *)event {
    (void)event;
    if (self.hoveredSegment != -1) {
        self.hoveredSegment = -1;
        [self setNeedsDisplay:YES];
    }
}

- (void)mouseDown:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    NSInteger idx = [self segmentAtPoint:pt];
    if (idx >= 0 && idx != self.selectedSegment) {
        self.selectedSegment = idx;
        [self setNeedsDisplay:YES];
        if (self.onChanged) self.onChanged(idx);
    }
}

- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    BOOL dark = self.darkMode;
    NSUInteger n = self.labels.count;
    if (n == 0) return;

    NSColor *trackBg = dark
        ? [NSColor colorWithSRGBRed:20.0/255.0 green:20.0/255.0 blue:22.0/255.0 alpha:1.0]
        : [NSColor colorWithSRGBRed:235.0/255.0 green:236.0/255.0 blue:240.0/255.0 alpha:1.0];
    NSColor *segActive = dark
        ? [NSColor colorWithSRGBRed:56.0/255.0 green:56.0/255.0 blue:60.0/255.0 alpha:1.0]
        : [NSColor whiteColor];
    NSColor *segBorder = dark
        ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.08]
        : [NSColor colorWithCalibratedWhite:0.0 alpha:0.08];
    NSColor *hovBg = dark
        ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.06]
        : [NSColor colorWithCalibratedWhite:0.0 alpha:0.045];
    NSColor *txtPrimary = dark
        ? [NSColor colorWithSRGBRed:245.0/255.0 green:245.0/255.0 blue:247.0/255.0 alpha:1.0]
        : [NSColor colorWithSRGBRed:28.0/255.0 green:28.0/255.0 blue:30.0/255.0 alpha:1.0];
    NSColor *txtSecondary = dark
        ? [NSColor colorWithSRGBRed:161.0/255.0 green:161.0/255.0 blue:166.0/255.0 alpha:1.0]
        : [NSColor colorWithSRGBRed:99.0/255.0 green:99.0/255.0 blue:104.0/255.0 alpha:1.0];

    [trackBg setFill];
    [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:7.5 yRadius:7.5] fill];

    CGFloat pad = 2.5;
    CGFloat cellW = (self.bounds.size.width - pad * 2.0) / (CGFloat)n;
    CGFloat cellH = self.bounds.size.height - pad * 2.0;

    for (NSUInteger i = 0; i < n; i++) {
        NSRect cell = NSMakeRect(pad + cellW * (CGFloat)i, pad, cellW, cellH);
        BOOL sel = ((NSInteger)i == self.selectedSegment);
        BOOL hov = ((NSInteger)i == self.hoveredSegment);
        if (sel) {
            NSBezierPath *pill = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(cell, 0.5, 0.5) xRadius:5.5 yRadius:5.5];
            [segActive setFill];
            [pill fill];
            [segBorder setStroke];
            pill.lineWidth = 0.7;
            [pill stroke];
        } else if (hov) {
            [hovBg setFill];
            [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(cell, 1.0, 1.0) xRadius:5.5 yRadius:5.5] fill];
        }

        NSDictionary *attrs = @{
            NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:(sel ? NSFontWeightMedium : NSFontWeightRegular)],
            NSForegroundColorAttributeName: sel ? txtPrimary : txtSecondary,
        };
        NSString *lbl = self.labels[i];
        NSSize sz = [lbl sizeWithAttributes:attrs];
        [lbl drawAtPoint:NSMakePoint(floor(NSMidX(cell) - sz.width * 0.5), floor(NSMidY(cell) - sz.height * 0.5))
          withAttributes:attrs];
    }
}

@end

@interface NullShotRecordFrameView : NSView
@property (nonatomic, assign) BOOL paused;
@end

@implementation NullShotRecordFrameView
- (BOOL)isOpaque { return NO; }
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    [[NSColor clearColor] setFill];
    NSRectFill(self.bounds);

    NSRect r = NSInsetRect(self.bounds, 3.0, 3.0);
    if (r.size.width < 6 || r.size.height < 6) return;

    // Unified crisp 1.8pt solid outline + inner white hairline (matches NullShotScrollFrameView 1:1)
    NSColor *borderCol = self.paused
        ? [NSColor colorWithSRGBRed:0.96 green:0.62 blue:0.04 alpha:0.95]
        : [NSColor colorWithSRGBRed:1.00 green:0.23 blue:0.19 alpha:0.95];
    [borderCol setStroke];
    NSBezierPath *outline = [NSBezierPath bezierPathWithRect:r];
    outline.lineWidth = 1.8;
    [outline stroke];

    NSRect inner = NSInsetRect(r, 1.0, 1.0);
    if (inner.size.width > 4 && inner.size.height > 4) {
        [[NSColor colorWithCalibratedWhite:1.0 alpha:0.45] setStroke];
        NSBezierPath *hair = [NSBezierPath bezierPathWithRect:inner];
        hair.lineWidth = 0.7;
        [hair stroke];
    }
}
@end

static BOOL gNullShotIsEnglish = NO;
static uint8_t gNullShotAppearanceMode = 0; // 0 = System, 1 = Light, 2 = Dark
#define NS_T(zh, en) (gNullShotIsEnglish ? (en) : (zh))

void ns_set_ui_language(bool is_english) {
    gNullShotIsEnglish = is_english ? YES : NO;
}

void ns_set_ui_appearance(uint8_t mode) {
    gNullShotAppearanceMode = mode;
    void (^apply)(void) = ^{
        if (mode == 1) {
            [NSApp setAppearance:[NSAppearance appearanceNamed:NSAppearanceNameAqua]];
        } else if (mode == 2) {
            [NSApp setAppearance:[NSAppearance appearanceNamed:NSAppearanceNameDarkAqua]];
        } else {
            [NSApp setAppearance:nil];
        }
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

static BOOL ns_is_dark_ui(void) {
    if (gNullShotAppearanceMode == 1) return NO;
    if (gNullShotAppearanceMode == 2) return YES;
    return [[NSApp effectiveAppearance]
        bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] == NSAppearanceNameDarkAqua;
}

@interface NullShotRecordHudController : NSObject
@property (nonatomic, strong) NullShotNonActivatingPanel *framePanel;
@property (nonatomic, strong) NullShotRecordFrameView *frameView;
@property (nonatomic, strong) NullShotNonActivatingPanel *hudPanel;
@property (nonatomic, strong) NSView *dotView;
@property (nonatomic, strong) NSTextField *timeLabel;
@property (nonatomic, strong) NSTextField *metaLabel;
@property (nonatomic, strong) NullShotUnifiedButton *pauseBtn;
@property (nonatomic, strong) NullShotUnifiedButton *stopBtn;
@property (nonatomic, copy) NSString *formatLabel;
@property (nonatomic, copy) NSString *badgeSuffix;
@property (nonatomic, assign) NsRecordHudActionCb actionCb;
@property (nonatomic, strong) NSTimer *keepAliveTimer;
@end

@implementation NullShotRecordHudController
- (void)onTogglePause:(id)sender {
    (void)sender;
    if (self.actionCb) {
        self.actionCb(1);
    }
}
- (void)onStop:(id)sender {
    (void)sender;
    if (self.actionCb) {
        self.actionCb(2);
    }
}
- (void)onKeepAlive:(NSTimer *)timer {
    (void)timer;
    if (self.framePanel) {
        self.framePanel.level = (NSWindowLevel)(CGShieldingWindowLevel() - 1);
        [self.framePanel orderFrontRegardless];
    }
    ns_raise_active_cam_preview_panel();
    if (self.hudPanel) {
        self.hudPanel.level = (NSWindowLevel)(CGShieldingWindowLevel() + 1);
        [self.hudPanel orderFrontRegardless];
    }
}
@end

static NullShotRecordHudController *gRecHudCtrl = nil;

void ns_hide_recording_panels(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gRecHudCtrl) return;
        [gRecHudCtrl.keepAliveTimer invalidate];
        gRecHudCtrl.keepAliveTimer = nil;
        [gRecHudCtrl.hudPanel orderOut:nil];
        [gRecHudCtrl.framePanel orderOut:nil];
        gRecHudCtrl.hudPanel = nil;
        gRecHudCtrl.framePanel = nil;
        gRecHudCtrl = nil;
    });
}

void ns_show_recording_panels(
    float global_x,
    float global_y,
    float logical_w,
    float logical_h,
    const char *format_label,
    uint32_t live_redaction_count,
    bool has_watermark,
    NsRecordHudActionCb on_action
) {
    NSString *fmtStr = format_label ? [NSString stringWithUTF8String:format_label] : @"MP4";
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gRecHudCtrl) {
            [gRecHudCtrl.keepAliveTimer invalidate];
            [gRecHudCtrl.hudPanel orderOut:nil];
            [gRecHudCtrl.framePanel orderOut:nil];
            gRecHudCtrl = nil;
        }

        CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
        if (primaryH < 100.0) primaryH = 1080.0;

        NSWindowCollectionBehavior behavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary |
            NSWindowCollectionBehaviorStationary |
            NSWindowCollectionBehaviorIgnoresCycle;

        NullShotRecordHudController *ctrl = [[NullShotRecordHudController alloc] init];
        ctrl.formatLabel = fmtStr;
        ctrl.actionCb = on_action;

        NSMutableString *suffix = [NSMutableString string];
        if (live_redaction_count > 0) {
            [suffix appendFormat:NS_T(@" · 遮挡 %u", @" · Mask %u"), live_redaction_count];
        }
        if (has_watermark) {
            [suffix appendString:NS_T(@" · 水印", @" · WM")];
        }
        ctrl.badgeSuffix = suffix;

        // 1. Click-through recording viewfinder frame hugging OUTSIDE the recorded region
        CGFloat pad = 3.0;
        CGFloat fx = (CGFloat)global_x - pad;
        CGFloat fw = (CGFloat)logical_w + pad * 2.0;
        CGFloat fh = (CGFloat)logical_h + pad * 2.0;
        CGFloat fy = primaryH - ((CGFloat)global_y + (CGFloat)logical_h + pad);

        NullShotNonActivatingPanel *framePanel = [[NullShotNonActivatingPanel alloc]
            initWithContentRect:NSMakeRect(fx, fy, fw, fh)
                      styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        framePanel.opaque = NO;
        framePanel.backgroundColor = [NSColor clearColor];
        framePanel.hasShadow = NO;
        framePanel.ignoresMouseEvents = YES;
        framePanel.floatingPanel = YES;
        framePanel.hidesOnDeactivate = NO;
        framePanel.canHide = NO;
        framePanel.level = (NSWindowLevel)(CGShieldingWindowLevel() - 1);
        framePanel.collectionBehavior = behavior;

        NullShotRecordFrameView *frameView = [[NullShotRecordFrameView alloc] initWithFrame:NSMakeRect(0, 0, fw, fh)];
        frameView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        framePanel.contentView = frameView;
        ctrl.framePanel = framePanel;
        ctrl.frameView = frameView;

        // 2. Clean Solid Floating Pill Control Bar (1:1 identical solid surface to Screenshot Toolbar — ZERO muddy behind-window bleed!)
        CGFloat hudW = 392.0;
        CGFloat hudH = 38.0;
        NSScreen *targetScr = [NSScreen mainScreen] ?: [NSScreen screens].firstObject;
        NSPoint regionCenterAppKit = NSMakePoint(
            (CGFloat)global_x + (CGFloat)logical_w * 0.5,
            primaryH - ((CGFloat)global_y + (CGFloat)logical_h * 0.5)
        );
        for (NSScreen *s in [NSScreen screens]) {
            if (NSPointInRect(regionCenterAppKit, s.frame)) {
                targetScr = s;
                break;
            }
        }
        NSRect vf = targetScr ? targetScr.visibleFrame : NSMakeRect(0, 0, 1440, 900);
        CGFloat regionBottomAppKit = primaryH - ((CGFloat)global_y + (CGFloat)logical_h);
        CGFloat hudX = (CGFloat)global_x;
        CGFloat hudAppKitY = regionBottomAppKit - hudH - 10.0;
        if (hudAppKitY < NSMinY(vf) + 8.0) {
            hudAppKitY = MAX(regionBottomAppKit + 10.0, NSMinY(vf) + 8.0);
            hudX = (CGFloat)global_x + 10.0;
        }
        CGFloat minX = NSMinX(vf) + 8.0;
        CGFloat maxX = MAX(minX, NSMaxX(vf) - hudW - 8.0);
        hudX = MIN(MAX(hudX, minX), maxX);
        CGFloat minY = NSMinY(vf) + 8.0;
        CGFloat maxY = MAX(minY, NSMaxY(vf) - hudH - 8.0);
        hudAppKitY = MIN(MAX(hudAppKitY, minY), maxY);

        NullShotNonActivatingPanel *hudPanel = [[NullShotNonActivatingPanel alloc]
            initWithContentRect:NSMakeRect(hudX, hudAppKitY, hudW, hudH)
                      styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        hudPanel.opaque = NO;
        hudPanel.backgroundColor = [NSColor clearColor];
        hudPanel.hasShadow = YES;
        hudPanel.ignoresMouseEvents = NO;
        hudPanel.floatingPanel = YES;
        hudPanel.becomesKeyOnlyIfNeeded = YES;
        hudPanel.hidesOnDeactivate = NO;
        hudPanel.canHide = NO;
        hudPanel.movableByWindowBackground = YES;
        hudPanel.level = (NSWindowLevel)CGShieldingWindowLevel();
        hudPanel.collectionBehavior = behavior;

        BOOL isDark = ns_is_dark_ui();
        NSView *bg = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, hudW, hudH)];
        bg.wantsLayer = YES;
        bg.layer.cornerRadius = 11.0;
        bg.layer.masksToBounds = YES;
        bg.layer.backgroundColor = isDark
            ? [NSColor colorWithSRGBRed:30.0/255.0 green:30.0/255.0 blue:33.0/255.0 alpha:0.98].CGColor
            : [NSColor colorWithSRGBRed:250.0/255.0 green:250.0/255.0 blue:252.0/255.0 alpha:0.99].CGColor;
        bg.layer.borderWidth = 0.85;
        bg.layer.borderColor = isDark
            ? [NSColor colorWithSRGBRed:56.0/255.0 green:56.0/255.0 blue:62.0/255.0 alpha:1.0].CGColor
            : [NSColor colorWithSRGBRed:222.0/255.0 green:224.0/255.0 blue:230.0/255.0 alpha:1.0].CGColor;

        NSColor *primaryTxt = isDark
            ? [NSColor colorWithSRGBRed:245.0/255.0 green:245.0/255.0 blue:247.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:28.0/255.0 green:28.0/255.0 blue:30.0/255.0 alpha:1.0];
        NSColor *secondaryTxt = isDark
            ? [NSColor colorWithSRGBRed:161.0/255.0 green:161.0/255.0 blue:166.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:99.0/255.0 green:99.0/255.0 blue:104.0/255.0 alpha:1.0];
        NSColor *appleRed = isDark
            ? [NSColor colorWithSRGBRed:255.0/255.0 green:69.0/255.0 blue:58.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:235.0/255.0 green:64.0/255.0 blue:52.0/255.0 alpha:1.0];

        // Recording status dot
        NSView *dot = [[NSView alloc] initWithFrame:NSMakeRect(13, 15, 8, 8)];
        dot.wantsLayer = YES;
        dot.layer.cornerRadius = 4.0;
        dot.layer.backgroundColor = appleRed.CGColor;
        [bg addSubview:dot];
        ctrl.dotView = dot;

        // Monospace timer
        NSTextField *timeLbl = [NSTextField labelWithString:@"00:00"];
        timeLbl.frame = NSMakeRect(27, 9, 52, 20);
        timeLbl.font = [NSFont monospacedDigitSystemFontOfSize:13.5 weight:NSFontWeightSemibold];
        timeLbl.textColor = primaryTxt;
        [bg addSubview:timeLbl];
        ctrl.timeLabel = timeLbl;

        // Format + frame count + clean text badges
        NSTextField *metaLbl = [NSTextField labelWithString:[NSString stringWithFormat:@"%@ · 0f%@", fmtStr, suffix]];
        metaLbl.frame = NSMakeRect(81, 11, 142, 16);
        metaLbl.font = [NSFont systemFontOfSize:11.0 weight:NSFontWeightRegular];
        metaLbl.textColor = secondaryTxt;
        metaLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        [bg addSubview:metaLbl];
        ctrl.metaLabel = metaLbl;

        // Subtle vertical divider matching toolbar_divider
        NSView *div = [[NSView alloc] initWithFrame:NSMakeRect(229, 8, 1, 22)];
        div.wantsLayer = YES;
        div.layer.backgroundColor = isDark
            ? [NSColor colorWithSRGBRed:58.0/255.0 green:58.0/255.0 blue:64.0/255.0 alpha:1.0].CGColor
            : [NSColor colorWithSRGBRed:230.0/255.0 green:232.0/255.0 blue:237.0/255.0 alpha:1.0].CGColor;
        [bg addSubview:div];

        // Unified Vector-Icon Pause / Resume button
        NullShotUnifiedButton *pauseBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSMakeRect(238, 5, 70, 28)];
        pauseBtn.darkMode = isDark;
        pauseBtn.btnStyle = NullShotBtnStyleSecondary;
        pauseBtn.btnIcon = NullShotBtnIconPause;
        pauseBtn.btnLabel = NS_T(@"暂停", @"Pause");
        pauseBtn.target = ctrl;
        pauseBtn.action = @selector(onTogglePause:);
        [bg addSubview:pauseBtn];
        ctrl.pauseBtn = pauseBtn;

        // Unified Vector-Icon Stop button
        NullShotUnifiedButton *stopBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSMakeRect(314, 5, 70, 28)];
        stopBtn.darkMode = isDark;
        stopBtn.btnStyle = NullShotBtnStyleDangerSolid;
        stopBtn.btnIcon = NullShotBtnIconStop;
        stopBtn.btnLabel = NS_T(@"停止", @"Stop");
        stopBtn.target = ctrl;
        stopBtn.action = @selector(onStop:);
        [bg addSubview:stopBtn];
        ctrl.stopBtn = stopBtn;

        hudPanel.contentView = bg;
        ctrl.hudPanel = hudPanel;

        [framePanel orderFrontRegardless];
        [hudPanel orderFrontRegardless];

        ctrl.keepAliveTimer = [NSTimer scheduledTimerWithTimeInterval:0.25
                                                               target:ctrl
                                                             selector:@selector(onKeepAlive:)
                                                             userInfo:nil
                                                              repeats:YES];
        gRecHudCtrl = ctrl;
    });
}

void ns_update_recording_panels(uint64_t elapsed_ms, uint64_t frames_written, bool is_paused) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gRecHudCtrl) return;
        uint64_t secs = elapsed_ms / 1000;
        uint64_t mins = secs / 60;
        uint64_t rem = secs % 60;
        gRecHudCtrl.timeLabel.stringValue = [NSString stringWithFormat:@"%02llu:%02llu", mins, rem];
        gRecHudCtrl.metaLabel.stringValue = [NSString stringWithFormat:@"%@ · %lluf%@",
            gRecHudCtrl.formatLabel, frames_written, gRecHudCtrl.badgeSuffix ?: @""];

        if (gRecHudCtrl.frameView.paused != (is_paused ? YES : NO)) {
            gRecHudCtrl.frameView.paused = is_paused ? YES : NO;
            [gRecHudCtrl.frameView setNeedsDisplay:YES];
        }
        gRecHudCtrl.dotView.layer.backgroundColor = is_paused
            ? [NSColor colorWithSRGBRed:0.96 green:0.62 blue:0.04 alpha:1.0].CGColor
            : [NSColor colorWithSRGBRed:235.0/255.0 green:64.0/255.0 blue:52.0/255.0 alpha:1.0].CGColor;
        gRecHudCtrl.pauseBtn.btnIcon = is_paused ? NullShotBtnIconPlay : NullShotBtnIconPause;
        gRecHudCtrl.pauseBtn.btnLabel = is_paused ? NS_T(@"继续", @"Resume") : NS_T(@"暂停", @"Pause");
        [gRecHudCtrl.pauseBtn setNeedsDisplay:YES];
    });
}

bool ns_copy_file_to_clipboard(const char *file_path) {
    @autoreleasepool {
        if (!file_path) return false;
        NSString *path = [NSString stringWithUTF8String:file_path];
        if (!path || ![[NSFileManager defaultManager] fileExistsAtPath:path]) return false;
        NSURL *fileURL = [NSURL fileURLWithPath:path];

        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        [pb clearContents];

        // Write standard NSURL file object (lets Cmd+V paste MP4/GIF directly into WeChat, Lark, Slack, Telegram, Finder!)
        BOOL ok = [pb writeObjects:@[fileURL]];

        // For GIF files, also attach raw GIF image data on the same item for apps that read image types directly
        if ([[path.pathExtension lowercaseString] isEqualToString:@"gif"]) {
            NSData *gifData = [NSData dataWithContentsOfFile:path];
            if (gifData) {
                [pb setData:gifData forType:@"com.compuserve.gif"];
            }
        }
        return ok ? true : false;
    }
}

// ── Unified Native macOS Standard Post-Recording Preview & Filmstrip Trim Editor ──

@interface NullShotEditorWindow : NSWindow
@property (nonatomic, copy) void (^onEscape)(void);
@property (nonatomic, copy) void (^onSpace)(void);
@end

@implementation NullShotEditorWindow
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return YES; }
- (void)keyDown:(NSEvent *)event {
    if (event.keyCode == 53) { // Esc
        if (self.onEscape) self.onEscape();
        return;
    }
    if (event.keyCode == 49) { // Space
        if (self.onSpace) self.onSpace();
        return;
    }
    [super keyDown:event];
}
@end

@interface NullShotPreviewStageView : NSView
@property (nonatomic, strong) AVPlayerLayer *playerLayer;
@property (nonatomic, strong) NSImageView *gifImageView;
@property (nonatomic, strong) NSView *playBadge;
@property (nonatomic, copy) void (^onTogglePlay)(void);
@end

@implementation NullShotPreviewStageView
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (void)layout {
    [super layout];
    if (self.playerLayer) {
        [CATransaction begin];
        [CATransaction setDisableActions:YES];
        self.playerLayer.frame = self.bounds;
        [CATransaction commit];
    }
    if (self.gifImageView) {
        self.gifImageView.frame = self.bounds;
    }
    if (self.playBadge) {
        CGFloat sz = 48.0;
        self.playBadge.frame = NSMakeRect(
            floor((self.bounds.size.width - sz) * 0.5),
            floor((self.bounds.size.height - sz) * 0.5),
            sz,
            sz
        );
    }
}
- (void)mouseDown:(NSEvent *)event {
    (void)event;
    if (self.onTogglePlay) {
        self.onTogglePlay();
    }
}
@end

@interface NullShotTrimTimelineView : NSView
@property (nonatomic, assign) double totalDuration;
@property (nonatomic, assign) double inTime;
@property (nonatomic, assign) double outTime;
@property (nonatomic, assign) double currentTime;
@property (nonatomic, assign) BOOL darkMode;
@property (nonatomic, copy) NSArray<NSImage *> *filmstripFrames;
@property (nonatomic, copy) void (^onScrub)(double timeSec, BOOL trimChanged);
@property (nonatomic, assign) NSInteger dragMode; // 0 = none, 1 = left handle, 2 = right handle, 3 = playhead
@end

@implementation NullShotTrimTimelineView

- (BOOL)mouseDownCanMoveWindow { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    (void)event;
    return YES;
}

- (NSRect)trackRect {
    CGFloat handleW = 14.0;
    return NSMakeRect(handleW, 4.0, MAX(20.0, self.bounds.size.width - handleW * 2.0), MAX(16.0, self.bounds.size.height - 8.0));
}

- (CGFloat)xForTime:(double)t {
    NSRect tr = [self trackRect];
    double dur = MAX(0.1, self.totalDuration);
    double frac = MIN(1.0, MAX(0.0, t / dur));
    return NSMinX(tr) + (CGFloat)frac * tr.size.width;
}

- (double)timeForX:(CGFloat)x {
    NSRect tr = [self trackRect];
    double frac = MIN(1.0, MAX(0.0, (x - NSMinX(tr)) / MAX(1.0, tr.size.width)));
    return frac * MAX(0.1, self.totalDuration);
}

- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    NSRect tr = [self trackRect];
    CGFloat handleW = 14.0;

    // 1. Recessed rounded filmstrip container
    NSBezierPath *clipPath = [NSBezierPath bezierPathWithRoundedRect:tr xRadius:7.0 yRadius:7.0];
    [NSGraphicsContext saveGraphicsState];
    [clipPath addClip];

    NSColor *trackBg = self.darkMode
        ? [NSColor colorWithCalibratedWhite:0.08 alpha:1.0]
        : [NSColor colorWithCalibratedWhite:0.88 alpha:1.0];
    [trackBg setFill];
    NSRectFill(tr);

    NSUInteger count = self.filmstripFrames.count;
    if (count > 0) {
        CGFloat cellW = tr.size.width / (CGFloat)count;
        for (NSUInteger i = 0; i < count; i++) {
            NSImage *img = self.filmstripFrames[i];
            NSRect cell = NSMakeRect(NSMinX(tr) + cellW * (CGFloat)i, NSMinY(tr), ceil(cellW) + 0.5, tr.size.height);
            NSSize imgSz = img.size;
            if (imgSz.width > 0 && imgSz.height > 0) {
                CGFloat scale = MAX(cell.size.width / imgSz.width, cell.size.height / imgSz.height);
                CGFloat dw = imgSz.width * scale;
                CGFloat dh = imgSz.height * scale;
                NSRect drawR = NSMakeRect(
                    NSMidX(cell) - dw * 0.5,
                    NSMidY(cell) - dh * 0.5,
                    dw,
                    dh
                );
                [NSGraphicsContext saveGraphicsState];
                [[NSBezierPath bezierPathWithRect:cell] addClip];
                [img drawInRect:drawR fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1.0];
                [NSGraphicsContext restoreGraphicsState];
            }
        }
    }

    // 2. Dim trimmed-out left & right regions
    CGFloat inX = [self xForTime:self.inTime];
    CGFloat outX = [self xForTime:self.outTime];
    [[NSColor colorWithCalibratedWhite:0.0 alpha:0.62] setFill];
    if (inX > NSMinX(tr)) {
        NSRectFill(NSMakeRect(NSMinX(tr), NSMinY(tr), inX - NSMinX(tr), tr.size.height));
    }
    if (outX < NSMaxX(tr)) {
        NSRectFill(NSMakeRect(outX, NSMinY(tr), NSMaxX(tr) - outX, tr.size.height));
    }
    [NSGraphicsContext restoreGraphicsState];

    // Subtle container outline
    NSColor *trackBorder = self.darkMode
        ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.14]
        : [NSColor colorWithCalibratedWhite:0.0 alpha:0.14];
    [trackBorder setStroke];
    clipPath.lineWidth = 0.8;
    [clipPath stroke];

    // 3. Crisp Apple Blue selection rails + wide rounded In / Out drag handles
    NSColor *blue = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:1.0];
    [blue setFill];
    CGFloat railH = 3.0;
    NSRectFill(NSMakeRect(inX, NSMaxY(tr) - railH, MAX(0.0, outX - inX), railH));
    NSRectFill(NSMakeRect(inX, NSMinY(tr), MAX(0.0, outX - inX), railH));

    // Left (In) handle — wide 14pt pill right outside/overlapping inX
    NSRect leftHandle = NSMakeRect(inX - handleW, NSMinY(tr), handleW, tr.size.height);
    NSBezierPath *lhPath = [NSBezierPath bezierPathWithRoundedRect:leftHandle xRadius:5.0 yRadius:5.0];
    [blue setFill];
    [lhPath fill];

    // Right (Out) handle — wide 14pt pill
    NSRect rightHandle = NSMakeRect(outX, NSMinY(tr), handleW, tr.size.height);
    NSBezierPath *rhPath = [NSBezierPath bezierPathWithRoundedRect:rightHandle xRadius:5.0 yRadius:5.0];
    [blue setFill];
    [rhPath fill];

    // Crisp white grip bars inside both handles
    [[NSColor colorWithCalibratedWhite:1.0 alpha:0.92] setFill];
    CGFloat gripH = MIN(18.0, tr.size.height * 0.42);
    CGFloat gripY = NSMidY(tr) - gripH * 0.5;
    [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(NSMidX(leftHandle) - 1.2, gripY, 2.4, gripH) xRadius:1.2 yRadius:1.2] fill];
    [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(NSMidX(rightHandle) - 1.2, gripY, 2.4, gripH) xRadius:1.2 yRadius:1.2] fill];

    // 4. Playhead scrubber line + cap
    CGFloat playX = MIN(outX, MAX(inX, [self xForTime:self.currentTime]));
    [[NSColor colorWithCalibratedWhite:0.0 alpha:0.45] setFill];
    NSRectFill(NSMakeRect(playX - 2.0, NSMinY(tr) - 2.0, 4.0, tr.size.height + 4.0));
    [[NSColor whiteColor] setFill];
    NSBezierPath *ph = [NSBezierPath bezierPathWithRoundedRect:NSMakeRect(playX - 1.25, NSMinY(tr) - 2.0, 2.5, tr.size.height + 4.0) xRadius:1.25 yRadius:1.25];
    [ph fill];
}

- (void)applyDragPoint:(NSPoint)pt {
    double minGap = MIN(0.25, MAX(0.05, self.totalDuration * 0.08));
    double t = [self timeForX:pt.x];
    if (self.dragMode == 1) {
        self.inTime = MIN(MAX(0.0, t), MAX(0.0, self.outTime - minGap));
        self.currentTime = self.inTime;
        [self setNeedsDisplay:YES];
        if (self.onScrub) self.onScrub(self.currentTime, YES);
    } else if (self.dragMode == 2) {
        self.outTime = MAX(MIN(self.totalDuration, t), MIN(self.totalDuration, self.inTime + minGap));
        self.currentTime = self.outTime;
        [self setNeedsDisplay:YES];
        if (self.onScrub) self.onScrub(self.currentTime, YES);
    } else if (self.dragMode == 3) {
        self.currentTime = MIN(self.outTime, MAX(self.inTime, t));
        [self setNeedsDisplay:YES];
        if (self.onScrub) self.onScrub(self.currentTime, NO);
    }
}

- (void)mouseDown:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    CGFloat inX = [self xForTime:self.inTime];
    CGFloat outX = [self xForTime:self.outTime];

    BOOL hitLeft = (pt.x >= inX - 20.0 && pt.x <= inX + 8.0);
    BOOL hitRight = (pt.x >= outX - 8.0 && pt.x <= outX + 20.0);
    if (hitLeft && hitRight) {
        self.dragMode = (fabs(pt.x - inX) <= fabs(pt.x - outX)) ? 1 : 2;
    } else if (hitLeft) {
        self.dragMode = 1;
    } else if (hitRight) {
        self.dragMode = 2;
    } else {
        self.dragMode = 3;
    }
    [self applyDragPoint:pt];
}

- (void)mouseDragged:(NSEvent *)event {
    if (self.dragMode == 0) return;
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    [self applyDragPoint:pt];
}

- (void)mouseUp:(NSEvent *)event {
    (void)event;
    self.dragMode = 0;
}

- (void)setFrameSize:(NSSize)newSize {
    [super setFrameSize:newSize];
    [self setNeedsDisplay:YES];
}

@end

@interface NullShotEditorRootView : NSView
@property (nonatomic, copy) void (^onLayout)(NSSize size);
@end

@implementation NullShotEditorRootView
- (void)layout {
    [super layout];
    if (self.onLayout) {
        self.onLayout(self.bounds.size);
    }
}
@end

@interface NullShotRecDoneController : NSObject <NSWindowDelegate> {
    CGImageSourceRef _gifSource;
}
@property (nonatomic, strong) NullShotEditorWindow *panel;
@property (nonatomic, copy) NSString *filePath;
@property (nonatomic, copy) NSString *formatLabel;
@property (nonatomic, assign) BOOL isMp4;
@property (nonatomic, assign) BOOL darkMode;
@property (nonatomic, assign) BOOL isPlaying;
@property (nonatomic, assign) double totalDurationSec;
@property (nonatomic, assign) double currentTimeSec;
@property (nonatomic, assign) CFTimeInterval lastGifTick;
@property (nonatomic, assign) NSInteger lastRenderedGifIdx;
@property (nonatomic, copy) NSArray<NSNumber *> *gifStartTimes;
@property (nonatomic, strong) NSTimer *gifTimer;
@property (nonatomic, strong) AVPlayer *player;
@property (nonatomic, strong) id playerTimeObserver;
@property (nonatomic, strong) NullShotPreviewStageView *previewStage;
@property (nonatomic, strong) NullShotTrimTimelineView *timelineView;
@property (nonatomic, strong) NullShotUnifiedButton *btnPlay;
@property (nonatomic, strong) NullShotUnifiedButton *btnSave;
@property (nonatomic, strong) NullShotUnifiedButton *btnCopy;
@property (nonatomic, strong) NullShotUnifiedButton *btnApplyTrim;
@property (nonatomic, strong) NullShotUnifiedButton *btnResetTrim;
@property (nonatomic, assign) BOOL finishSaveAfterApply;
@property (nonatomic, assign) BOOL isProcessingMedia;
@property (nonatomic, strong) NullShotSegmentedControl *qualitySeg;
@property (nonatomic, strong) NSTextField *metaLabel;
@property (nonatomic, strong) NSTextField *inTimeLabel;
@property (nonatomic, strong) NSTextField *durTimeLabel;
@property (nonatomic, strong) NSTextField *outTimeLabel;
@property (nonatomic, strong) NSTextField *statusLabel;
@end

static NSString *ns_unique_save_as_filename(NSString *dirPath, NSString *fileName) {
    NSFileManager *fm = [NSFileManager defaultManager];
    if (![fm fileExistsAtPath:[dirPath stringByAppendingPathComponent:fileName]]) {
        return fileName;
    }
    NSString *stem = [fileName stringByDeletingPathExtension];
    NSString *ext = [fileName pathExtension];
    for (int idx = 2; idx < 1000; idx++) {
        NSString *candidate = ext.length > 0
            ? [NSString stringWithFormat:@"%@_%d.%@", stem, idx, ext]
            : [NSString stringWithFormat:@"%@_%d", stem, idx];
        if (![fm fileExistsAtPath:[dirPath stringByAppendingPathComponent:candidate]]) {
            return candidate;
        }
    }
    return fileName;
}

static NSString *ns_format_bytes(unsigned long long bytes) {
    if (bytes >= 1024ULL * 1024ULL) {
        return [NSString stringWithFormat:@"%.1f MB", (double)bytes / (1024.0 * 1024.0)];
    }
    return [NSString stringWithFormat:@"%.0f KB", MAX(1.0, (double)bytes / 1024.0)];
}

static NSString *ns_format_timecode(double sec) {
    if (!isfinite(sec) || sec < 0.0) sec = 0.0;
    int mins = (int)(sec / 60.0);
    double rem = sec - (double)mins * 60.0;
    return [NSString stringWithFormat:@"%02d:%04.1f", mins, rem];
}

static double ns_gif_frame_delay(CGImageSourceRef src, size_t idx) {
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(src, idx, NULL);
    double delay = 0.08;
    if (props) {
        CFDictionaryRef gif = CFDictionaryGetValue(props, kCGImagePropertyGIFDictionary);
        if (gif) {
            CFNumberRef un = CFDictionaryGetValue(gif, kCGImagePropertyGIFUnclampedDelayTime);
            CFNumberRef cl = CFDictionaryGetValue(gif, kCGImagePropertyGIFDelayTime);
            double v = 0.0;
            if (un && CFNumberGetValue(un, kCFNumberDoubleType, &v) && v > 0.005) {
                delay = v;
            } else if (cl && CFNumberGetValue(cl, kCFNumberDoubleType, &v) && v > 0.005) {
                delay = v;
            }
        }
        CFRelease(props);
    }
    return MAX(0.02, delay);
}

static BOOL ns_process_gif_trim_compress(NSString *srcPath, NSString *dstPath, double st, double en, NSInteger mode, double *outNewDur) {
    NSURL *srcUrl = [NSURL fileURLWithPath:srcPath];
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)srcUrl, NULL);
    if (!src) return NO;
    size_t total = CGImageSourceGetCount(src);
    if (total == 0) {
        CFRelease(src);
        return NO;
    }

    size_t maxPx = (mode == 2) ? 480 : (mode == 1 ? 720 : 0);
    size_t stride = (mode == 2 && total > 6) ? 2 : 1;

    NSMutableArray<NSNumber *> *keptIndices = [NSMutableArray array];
    NSMutableArray<NSNumber *> *keptDelays = [NSMutableArray array];
    double t = 0.0;
    double accumDelay = 0.0;
    size_t keptCountInRange = 0;
    for (size_t i = 0; i < total; i++) {
        double d = ns_gif_frame_delay(src, i);
        double mid = t + d * 0.5;
        t += d;
        if (mid >= st && mid <= en) {
            accumDelay += d;
            if ((keptCountInRange % stride) == 0) {
                [keptIndices addObject:@(i)];
                [keptDelays addObject:@(accumDelay)];
                accumDelay = 0.0;
            }
            keptCountInRange++;
        }
    }
    if (keptIndices.count == 0) {
        [keptIndices addObject:@(0)];
        [keptDelays addObject:@(ns_gif_frame_delay(src, 0))];
    } else if (accumDelay > 0.001) {
        NSUInteger last = keptDelays.count - 1;
        keptDelays[last] = @([keptDelays[last] doubleValue] + accumDelay);
    }

    NSURL *dstUrl = [NSURL fileURLWithPath:dstPath];
    CGImageDestinationRef dst = CGImageDestinationCreateWithURL(
        (__bridge CFURLRef)dstUrl,
        (__bridge CFStringRef)UTTypeGIF.identifier,
        keptIndices.count,
        NULL
    );
    if (!dst) {
        CFRelease(src);
        return NO;
    }

    NSDictionary *fileProps = @{
        (__bridge NSString *)kCGImagePropertyGIFDictionary: @{
            (__bridge NSString *)kCGImagePropertyGIFLoopCount: @(0),
        }
    };
    CGImageDestinationSetProperties(dst, (__bridge CFDictionaryRef)fileProps);

    double newDur = 0.0;
    for (NSUInteger k = 0; k < keptIndices.count; k++) {
        size_t idx = [keptIndices[k] unsignedLongValue];
        double delay = [keptDelays[k] doubleValue];
        newDur += delay;
        CGImageRef frame = NULL;
        if (maxPx > 0) {
            NSDictionary *thumbOpts = @{
                (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
                (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(maxPx),
                (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
            };
            frame = CGImageSourceCreateThumbnailAtIndex(src, idx, (__bridge CFDictionaryRef)thumbOpts);
        } else {
            frame = CGImageSourceCreateImageAtIndex(src, idx, NULL);
        }
        if (frame) {
            NSDictionary *frameProps = @{
                (__bridge NSString *)kCGImagePropertyGIFDictionary: @{
                    (__bridge NSString *)kCGImagePropertyGIFUnclampedDelayTime: @(delay),
                    (__bridge NSString *)kCGImagePropertyGIFDelayTime: @(delay),
                }
            };
            CGImageDestinationAddImage(dst, frame, (__bridge CFDictionaryRef)frameProps);
            CGImageRelease(frame);
        }
    }

    BOOL ok = CGImageDestinationFinalize(dst);
    CFRelease(dst);
    CFRelease(src);
    if (outNewDur) *outNewDur = MAX(0.25, newDur);
    return ok;
}

static NullShotRecDoneController *gRecDoneCtrl = nil;

@implementation NullShotRecDoneController

- (void)dealloc {
    [self teardownMedia];
}

- (void)teardownMedia {
    self.isPlaying = NO;
    if (self.gifTimer) {
        [self.gifTimer invalidate];
        self.gifTimer = nil;
    }
    if (self.player) {
        [self.player pause];
        if (self.playerTimeObserver) {
            [self.player removeTimeObserver:self.playerTimeObserver];
            self.playerTimeObserver = nil;
        }
        [self.player replaceCurrentItemWithPlayerItem:nil];
    }
    if (_gifSource) {
        CFRelease(_gifSource);
        _gifSource = NULL;
    }
    self.gifStartTimes = nil;
    self.lastRenderedGifIdx = -1;
}

- (void)windowWillClose:(NSNotification *)notification {
    (void)notification;
    [self teardownMedia];
    if (gRecDoneActiveWindow == self.panel) {
        gRecDoneActiveWindow = nil;
    }
    self.panel.delegate = nil;
    self.panel = nil;
    if (gRecDoneCtrl == self) {
        gRecDoneCtrl = nil;
    }
    ns_restore_dock_policy_after_editor_close();
}

- (void)dismissPanel {
    [self teardownMedia];
    if (gRecDoneActiveWindow == self.panel) {
        gRecDoneActiveWindow = nil;
    }
    if (self.panel) {
        self.panel.delegate = nil;
        [self.panel orderOut:nil];
        [self.panel close];
        self.panel = nil;
    }
    if (gRecDoneCtrl == self) {
        gRecDoneCtrl = nil;
    }
    ns_restore_dock_policy_after_editor_close();
}

- (void)updatePlayButtonUI {
    self.btnPlay.btnIcon = self.isPlaying ? NullShotBtnIconPause : NullShotBtnIconPlay;
    [self.btnPlay setNeedsDisplay:YES];
    self.previewStage.playBadge.hidden = self.isPlaying;
}

- (void)updateTimeReadouts {
    double st = self.timelineView.inTime;
    double en = self.timelineView.outTime;
    double keep = MAX(0.0, en - st);
    self.inTimeLabel.stringValue = [NSString stringWithFormat:NS_T(@"起点 %@", @"In %@"), ns_format_timecode(st)];
    self.durTimeLabel.stringValue = [NSString stringWithFormat:NS_T(@"保留 %@ / 共 %@", @"Keep %@ / %@"),
        ns_format_timecode(keep), ns_format_timecode(self.totalDurationSec)];
    self.outTimeLabel.stringValue = [NSString stringWithFormat:NS_T(@"终点 %@", @"Out %@"), ns_format_timecode(en)];
    BOOL trimmed = (st > 0.05 || en < self.totalDurationSec - 0.05);
    BOOL hasPendingEdit = trimmed || (self.qualitySeg && self.qualitySeg.selectedSegment != 0);
    self.btnResetTrim.enabled = trimmed;
    [self.btnResetTrim setNeedsDisplay:YES];
    self.btnApplyTrim.enabled = hasPendingEdit;
    [self.btnApplyTrim setNeedsDisplay:YES];
}

- (void)showGifFrameAtTime:(double)sec force:(BOOL)force {
    if (!_gifSource || self.gifStartTimes.count == 0) return;
    NSUInteger count = self.gifStartTimes.count;
    NSUInteger lo = 0, hi = count - 1;
    while (lo < hi) {
        NSUInteger mid = (lo + hi + 1) / 2;
        if ([self.gifStartTimes[mid] doubleValue] <= sec) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    NSInteger idx = (NSInteger)lo;
    if (!force && idx == self.lastRenderedGifIdx) return;
    self.lastRenderedGifIdx = idx;
    NSDictionary *opts = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(1280),
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
    };
    CGImageRef cg = CGImageSourceCreateThumbnailAtIndex(_gifSource, (size_t)idx, (__bridge CFDictionaryRef)opts);
    if (!cg) {
        cg = CGImageSourceCreateImageAtIndex(_gifSource, (size_t)idx, NULL);
    }
    if (cg) {
        NSImage *img = [[NSImage alloc] initWithCGImage:cg size:NSZeroSize];
        CGImageRelease(cg);
        self.previewStage.gifImageView.image = img;
    }
}

- (void)seekToTime:(double)sec {
    double clamped = MIN(self.totalDurationSec, MAX(0.0, sec));
    self.currentTimeSec = clamped;
    self.timelineView.currentTime = clamped;
    [self.timelineView setNeedsDisplay:YES];
    if (self.isMp4 && self.player) {
        CMTime target = CMTimeMakeWithSeconds(clamped, 600);
        [self.player seekToTime:target toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
    } else if (!self.isMp4) {
        [self showGifFrameAtTime:clamped force:NO];
    }
}

- (void)pausePlayback {
    if (!self.isPlaying) return;
    self.isPlaying = NO;
    if (self.isMp4 && self.player) {
        [self.player pause];
    }
    if (self.gifTimer) {
        [self.gifTimer invalidate];
        self.gifTimer = nil;
    }
    [self updatePlayButtonUI];
}

- (void)onGifTick:(NSTimer *)timer {
    (void)timer;
    if (!self.isPlaying || self.isMp4) return;
    CFTimeInterval now = CACurrentMediaTime();
    double dt = MIN(0.15, MAX(0.0, now - self.lastGifTick));
    self.lastGifTick = now;
    double next = self.currentTimeSec + dt;
    if (next >= self.timelineView.outTime - 0.01) {
        next = self.timelineView.inTime;
    }
    self.currentTimeSec = next;
    self.timelineView.currentTime = next;
    [self.timelineView setNeedsDisplay:YES];
    [self showGifFrameAtTime:next force:NO];
}

- (void)togglePlay {
    if (self.isPlaying) {
        [self pausePlayback];
        return;
    }
    if (self.currentTimeSec < self.timelineView.inTime || self.currentTimeSec >= self.timelineView.outTime - 0.05) {
        [self seekToTime:self.timelineView.inTime];
    }
    self.isPlaying = YES;
    [self updatePlayButtonUI];
    if (self.isMp4 && self.player) {
        [self.player play];
    } else if (!self.isMp4) {
        self.lastGifTick = CACurrentMediaTime();
        self.gifTimer = [NSTimer scheduledTimerWithTimeInterval:1.0 / 30.0
                                                         target:self
                                                       selector:@selector(onGifTick:)
                                                       userInfo:nil
                                                        repeats:YES];
    }
}

- (void)refreshHeaderMetaWithDims:(NSString *)dims {
    unsigned long long bytes = [[[NSFileManager defaultManager] attributesOfItemAtPath:self.filePath error:nil] fileSize];
    uint64_t secs = (uint64_t)llround(self.totalDurationSec);
    NSString *durStr = [NSString stringWithFormat:@"%02llu:%02llu", secs / 60, secs % 60];
    if (dims.length > 0) {
        self.metaLabel.stringValue = [NSString stringWithFormat:@"%@ · %@ · %@", durStr, ns_format_bytes(bytes), dims];
    } else {
        self.metaLabel.stringValue = [NSString stringWithFormat:@"%@ · %@", durStr, ns_format_bytes(bytes)];
    }
}

- (void)loadMediaAndFilmstrip {
    [self teardownMedia];
    NSString *path = [self.filePath copy];
    if (!path || ![[NSFileManager defaultManager] fileExistsAtPath:path]) return;

    __weak NullShotRecDoneController *weakSelf = self;
    if (self.isMp4) {
        NSURL *url = [NSURL fileURLWithPath:path];
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
        double dur = CMTimeGetSeconds(asset.duration);
        if (isfinite(dur) && dur > 0.1) {
            self.totalDurationSec = dur;
        }
        NSString *dims = @"";
        NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:AVMediaTypeVideo];
        if (tracks.count > 0) {
            CGSize ns = tracks.firstObject.naturalSize;
            if (ns.width > 0 && ns.height > 0) {
                dims = [NSString stringWithFormat:@"%.0f×%.0f", fabs(ns.width), fabs(ns.height)];
            }
        }
        [self refreshHeaderMetaWithDims:dims];

        AVPlayerItem *item = [AVPlayerItem playerItemWithAsset:asset];
        if (!self.player) {
            self.player = [AVPlayer playerWithPlayerItem:item];
            self.player.actionAtItemEnd = AVPlayerActionAtItemEndNone;
            self.previewStage.playerLayer.player = self.player;
        } else {
            [self.player replaceCurrentItemWithPlayerItem:item];
        }
        self.previewStage.playerLayer.hidden = NO;
        self.previewStage.gifImageView.hidden = YES;

        self.playerTimeObserver = [self.player addPeriodicTimeObserverForInterval:CMTimeMake(1, 30)
                                                                            queue:dispatch_get_main_queue()
                                                                       usingBlock:^(CMTime time) {
            NullShotRecDoneController *strongSelf = weakSelf;
            if (!strongSelf || !strongSelf.isPlaying) return;
            double sec = CMTimeGetSeconds(time);
            if (!isfinite(sec)) return;
            if (sec >= strongSelf.timelineView.outTime - 0.03) {
                CMTime loopIn = CMTimeMakeWithSeconds(strongSelf.timelineView.inTime, 600);
                [strongSelf.player seekToTime:loopIn toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
                sec = strongSelf.timelineView.inTime;
            }
            strongSelf.currentTimeSec = sec;
            strongSelf.timelineView.currentTime = sec;
            [strongSelf.timelineView setNeedsDisplay:YES];
        }];

        self.timelineView.totalDuration = self.totalDurationSec;
        self.timelineView.inTime = 0.0;
        self.timelineView.outTime = self.totalDurationSec;
        self.timelineView.currentTime = 0.0;
        self.currentTimeSec = 0.0;
        [self.timelineView setNeedsDisplay:YES];
        [self updateTimeReadouts];
        [self updatePlayButtonUI];

        // Generate 10 crisp filmstrip frames asynchronously
        double totalSnap = self.totalDurationSec;
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
            gen.appliesPreferredTrackTransform = YES;
            gen.maximumSize = CGSizeMake(180, 110);
            gen.requestedTimeToleranceBefore = CMTimeMakeWithSeconds(0.25, 600);
            gen.requestedTimeToleranceAfter = CMTimeMakeWithSeconds(0.25, 600);
            NSMutableArray<NSImage *> *frames = [NSMutableArray arrayWithCapacity:10];
            NSUInteger count = 10;
            for (NSUInteger i = 0; i < count; i++) {
                double frac = (count <= 1) ? 0.0 : ((double)i / (double)(count - 1)) * 0.96;
                CMTime tm = CMTimeMakeWithSeconds(totalSnap * frac, 600);
                CGImageRef cg = [gen copyCGImageAtTime:tm actualTime:NULL error:nil];
                if (cg) {
                    [frames addObject:[[NSImage alloc] initWithCGImage:cg size:NSZeroSize]];
                    CGImageRelease(cg);
                }
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                NullShotRecDoneController *strongSelf = weakSelf;
                if (!strongSelf) return;
                strongSelf.timelineView.filmstripFrames = frames;
                [strongSelf.timelineView setNeedsDisplay:YES];
            });
        });
    } else {
        NSURL *url = [NSURL fileURLWithPath:path];
        _gifSource = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
        NSMutableArray<NSNumber *> *starts = [NSMutableArray array];
        double accum = 0.0;
        NSString *dims = @"";
        if (_gifSource) {
            size_t cnt = CGImageSourceGetCount(_gifSource);
            if (cnt > 0) {
                CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(_gifSource, 0, NULL);
                if (props) {
                    NSNumber *pw = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelWidth);
                    NSNumber *ph = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelHeight);
                    if (pw && ph) {
                        dims = [NSString stringWithFormat:@"%d×%d", pw.intValue, ph.intValue];
                    }
                    CFRelease(props);
                }
            }
            for (size_t i = 0; i < cnt; i++) {
                [starts addObject:@(accum)];
                accum += ns_gif_frame_delay(_gifSource, i);
            }
        }
        self.gifStartTimes = starts;
        self.totalDurationSec = MAX(0.3, accum);
        [self refreshHeaderMetaWithDims:dims];

        self.previewStage.playerLayer.hidden = YES;
        self.previewStage.gifImageView.hidden = NO;

        self.timelineView.totalDuration = self.totalDurationSec;
        self.timelineView.inTime = 0.0;
        self.timelineView.outTime = self.totalDurationSec;
        self.timelineView.currentTime = 0.0;
        self.currentTimeSec = 0.0;
        [self showGifFrameAtTime:0.0 force:YES];
        [self.timelineView setNeedsDisplay:YES];
        [self updateTimeReadouts];
        [self updatePlayButtonUI];

        // Generate 10 GIF filmstrip thumbnails asynchronously
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            CGImageSourceRef bgSrc = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
            if (!bgSrc) return;
            size_t total = CGImageSourceGetCount(bgSrc);
            NSMutableArray<NSImage *> *frames = [NSMutableArray arrayWithCapacity:10];
            if (total > 0) {
                NSDictionary *opts = @{
                    (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
                    (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(180),
                    (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
                };
                NSUInteger count = 10;
                for (NSUInteger i = 0; i < count; i++) {
                    size_t idx = (total <= 1) ? 0 : (size_t)((double)i * (double)(total - 1) / (double)(count - 1));
                    CGImageRef cg = CGImageSourceCreateThumbnailAtIndex(bgSrc, idx, (__bridge CFDictionaryRef)opts);
                    if (cg) {
                        [frames addObject:[[NSImage alloc] initWithCGImage:cg size:NSZeroSize]];
                        CGImageRelease(cg);
                    }
                }
            }
            CFRelease(bgSrc);
            dispatch_async(dispatch_get_main_queue(), ^{
                NullShotRecDoneController *strongSelf = weakSelf;
                if (!strongSelf) return;
                strongSelf.timelineView.filmstripFrames = frames;
                [strongSelf.timelineView setNeedsDisplay:YES];
            });
        });
    }
}

- (void)onClose:(id)sender {
    (void)sender;
    [self dismissPanel];
}

- (void)onPlayPause:(id)sender {
    (void)sender;
    [self togglePlay];
}

- (void)onResetTrim:(id)sender {
    (void)sender;
    [self pausePlayback];
    self.timelineView.inTime = 0.0;
    self.timelineView.outTime = self.totalDurationSec;
    [self seekToTime:0.0];
    [self updateTimeReadouts];
}

- (void)completeSilentSaveFeedbackWithSize:(unsigned long long)bytes {
    NSString *dirName = [[self.filePath stringByDeletingLastPathComponent] lastPathComponent];
    if (dirName.length == 0) {
        dirName = NS_T(@"默认目录", @"folder");
    }
    self.statusLabel.textColor = [NSColor colorWithSRGBRed:40.0/255.0 green:184.0/255.0 blue:88.0/255.0 alpha:1.0];
    if (bytes > 0) {
        self.statusLabel.stringValue = [NSString stringWithFormat:NS_T(@"已保存至 %@ · %@ ✓", @"Saved to %@ · %@ ✓"),
            dirName, ns_format_bytes(bytes)];
    } else {
        self.statusLabel.stringValue = [NSString stringWithFormat:NS_T(@"已保存至 %@ ✓", @"Saved to %@ ✓"), dirName];
    }
    self.btnSave.btnStyle = NullShotBtnStyleSuccessSolid;
    [self.btnSave setNeedsDisplay:YES];
    __weak NullShotRecDoneController *weakSelf = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.70 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        NullShotRecDoneController *strongSelf = weakSelf;
        if (strongSelf) {
            [strongSelf dismissPanel];
        }
    });
}

- (void)onApplyTrim:(id)sender {
    (void)sender;
    if (!self.filePath || self.totalDurationSec <= 0.25 || self.isProcessingMedia) return;
    double st = self.timelineView.inTime;
    double en = self.timelineView.outTime;
    if (en - st < 0.2) return;

    NSInteger qMode = self.qualitySeg ? self.qualitySeg.selectedSegment : 0;
    BOOL hasTrim = (st > 0.05 || en < self.totalDurationSec - 0.05);
    BOOL hasCompress = (qMode != 0);
    if (!hasTrim && !hasCompress) {
        if (self.finishSaveAfterApply) {
            self.finishSaveAfterApply = NO;
            unsigned long long curBytes = [[[NSFileManager defaultManager] attributesOfItemAtPath:self.filePath error:nil] fileSize];
            [self completeSilentSaveFeedbackWithSize:curBytes];
            return;
        }
        self.statusLabel.textColor = self.darkMode
            ? [NSColor colorWithCalibratedWhite:0.72 alpha:1.0]
            : [NSColor colorWithCalibratedWhite:0.42 alpha:1.0];
        self.statusLabel.stringValue = NS_T(@"请先拖动蓝柄裁剪或选择压缩档位", @"Drag blue handles or pick a quality preset");
        return;
    }

    [self pausePlayback];
    self.isProcessingMedia = YES;
    NSString *srcPath = [self.filePath copy];
    unsigned long long oldBytes = [[[NSFileManager defaultManager] attributesOfItemAtPath:srcPath error:nil] fileSize];

    NSColor *accentBlue = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:1.0];
    self.btnApplyTrim.enabled = NO;
    self.btnSave.enabled = NO;
    self.statusLabel.textColor = accentBlue;
    self.statusLabel.stringValue = NS_T(@"正在处理视频…", @"Processing…");
    self.btnApplyTrim.btnLabel = NS_T(@"处理中…", @"Working…");
    [self.btnApplyTrim setNeedsDisplay:YES];

    // Release active playback handles before overwriting srcPath
    [self teardownMedia];

    if (!self.isMp4) {
        NSString *tmpPath = [srcPath stringByAppendingString:@".opt.gif"];
        [[NSFileManager defaultManager] removeItemAtPath:tmpPath error:nil];
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            double newDur = MAX(0.25, en - st);
            BOOL ok = ns_process_gif_trim_compress(srcPath, tmpPath, st, en, qMode, &newDur);
            dispatch_async(dispatch_get_main_queue(), ^{
                self.isProcessingMedia = NO;
                self.btnApplyTrim.enabled = YES;
                self.btnSave.enabled = YES;
                BOOL shouldFinishSave = self.finishSaveAfterApply;
                self.finishSaveAfterApply = NO;
                NSFileManager *fm = [NSFileManager defaultManager];
                if (ok && [fm fileExistsAtPath:tmpPath]) {
                    [fm removeItemAtPath:srcPath error:nil];
                    [fm moveItemAtPath:tmpPath toPath:srcPath error:nil];
                    unsigned long long newBytes = [[fm attributesOfItemAtPath:srcPath error:nil] fileSize];
                    self.qualitySeg.selectedSegment = 0;
                    [self.qualitySeg setNeedsDisplay:YES];
                    self.btnApplyTrim.btnLabel = NS_T(@"裁剪 / 压缩", @"Trim / Opt");
                    [self.btnApplyTrim setNeedsDisplay:YES];
                    if (shouldFinishSave) {
                        [self completeSilentSaveFeedbackWithSize:newBytes];
                        return;
                    }
                    [self loadMediaAndFilmstrip];
                    self.statusLabel.textColor = [NSColor colorWithSRGBRed:40.0/255.0 green:184.0/255.0 blue:88.0/255.0 alpha:1.0];
                    self.statusLabel.stringValue = [NSString stringWithFormat:NS_T(@"已完成 · %@ → %@ ✓", @"Done · %@ → %@ ✓"),
                        ns_format_bytes(oldBytes), ns_format_bytes(newBytes)];
                } else {
                    [fm removeItemAtPath:tmpPath error:nil];
                    [self loadMediaAndFilmstrip];
                    self.statusLabel.textColor = [NSColor colorWithSRGBRed:235.0/255.0 green:64.0/255.0 blue:52.0/255.0 alpha:1.0];
                    self.statusLabel.stringValue = NS_T(@"GIF 处理失败", @"GIF processing failed");
                    self.btnApplyTrim.btnLabel = NS_T(@"裁剪 / 压缩", @"Trim / Opt");
                    [self.btnApplyTrim setNeedsDisplay:YES];
                }
            });
        });
        return;
    }

    NSString *tmpPath = [srcPath stringByAppendingString:@".trim.mp4"];
    [[NSFileManager defaultManager] removeItemAtPath:tmpPath error:nil];

    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:srcPath] options:nil];
    NSString *presetName = AVAssetExportPresetPassthrough;
    if (qMode == 1) {
        presetName = AVAssetExportPreset1280x720;
    } else if (qMode == 2) {
        presetName = AVAssetExportPresetMediumQuality;
    }
    AVAssetExportSession *exporter = [[AVAssetExportSession alloc] initWithAsset:asset
                                                                      presetName:presetName];
    if (!exporter) {
        exporter = [[AVAssetExportSession alloc] initWithAsset:asset
                                                    presetName:AVAssetExportPresetPassthrough];
    }
    exporter.outputURL = [NSURL fileURLWithPath:tmpPath];
    exporter.outputFileType = AVFileTypeMPEG4;
    exporter.shouldOptimizeForNetworkUse = YES;
    CMTime startT = CMTimeMakeWithSeconds(st, 600);
    CMTime durT = CMTimeMakeWithSeconds(MAX(0.25, en - st), 600);
    exporter.timeRange = CMTimeRangeMake(startT, durT);

    [exporter exportAsynchronouslyWithCompletionHandler:^{
        dispatch_async(dispatch_get_main_queue(), ^{
            self.isProcessingMedia = NO;
            self.btnApplyTrim.enabled = YES;
            self.btnSave.enabled = YES;
            BOOL shouldFinishSave = self.finishSaveAfterApply;
            self.finishSaveAfterApply = NO;
            if (exporter.status == AVAssetExportSessionStatusCompleted) {
                NSFileManager *fm = [NSFileManager defaultManager];
                [fm removeItemAtPath:srcPath error:nil];
                [fm moveItemAtPath:tmpPath toPath:srcPath error:nil];
                unsigned long long newBytes = [[fm attributesOfItemAtPath:srcPath error:nil] fileSize];
                self.qualitySeg.selectedSegment = 0;
                [self.qualitySeg setNeedsDisplay:YES];
                self.btnApplyTrim.btnLabel = NS_T(@"裁剪 / 压缩", @"Trim / Opt");
                [self.btnApplyTrim setNeedsDisplay:YES];
                if (shouldFinishSave) {
                    [self completeSilentSaveFeedbackWithSize:newBytes];
                    return;
                }
                [self loadMediaAndFilmstrip];
                self.statusLabel.textColor = [NSColor colorWithSRGBRed:40.0/255.0 green:184.0/255.0 blue:88.0/255.0 alpha:1.0];
                self.statusLabel.stringValue = [NSString stringWithFormat:NS_T(@"已完成 · %@ → %@ ✓", @"Done · %@ → %@ ✓"),
                    ns_format_bytes(oldBytes), ns_format_bytes(newBytes)];
            } else {
                [[NSFileManager defaultManager] removeItemAtPath:tmpPath error:nil];
                [self loadMediaAndFilmstrip];
                self.statusLabel.textColor = [NSColor colorWithSRGBRed:235.0/255.0 green:64.0/255.0 blue:52.0/255.0 alpha:1.0];
                self.statusLabel.stringValue = NS_T(@"处理失败（片段过短或格式受限）", @"Processing failed");
                self.btnApplyTrim.btnLabel = NS_T(@"裁剪 / 压缩", @"Trim / Opt");
                [self.btnApplyTrim setNeedsDisplay:YES];
            }
        });
    }];
}

- (void)onSave:(id)sender {
    if (!self.filePath) return;
    if (([NSEvent modifierFlags] & NSEventModifierFlagOption) != 0) {
        [self onSaveAs:sender];
        return;
    }
    if (self.isProcessingMedia) {
        self.finishSaveAfterApply = YES;
        return;
    }
    double st = self.timelineView.inTime;
    double en = self.timelineView.outTime;
    NSInteger qMode = self.qualitySeg ? self.qualitySeg.selectedSegment : 0;
    BOOL hasTrim = (self.totalDurationSec > 0.25 && en - st >= 0.2 && (st > 0.05 || en < self.totalDurationSec - 0.05));
    BOOL hasCompress = (self.totalDurationSec > 0.25 && qMode != 0);
    if (hasTrim || hasCompress) {
        self.finishSaveAfterApply = YES;
        [self onApplyTrim:sender];
        return;
    }
    unsigned long long curBytes = [[[NSFileManager defaultManager] attributesOfItemAtPath:self.filePath error:nil] fileSize];
    [self completeSilentSaveFeedbackWithSize:curBytes];
}

- (void)onCopy:(id)sender {
    (void)sender;
    if (!self.filePath) return;
    if (ns_copy_file_to_clipboard([self.filePath UTF8String])) {
        self.btnCopy.btnStyle = NullShotBtnStyleSuccessSolid;
        self.btnCopy.btnIcon = NullShotBtnIconNone;
        self.btnCopy.btnLabel = NS_T(@"已复制 ✓", @"Copied ✓");
        [self.btnCopy setNeedsDisplay:YES];
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.85 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            [self dismissPanel];
        });
    }
}

- (void)onSaveAs:(id)sender {
    (void)sender;
    if (!self.filePath || self.isProcessingMedia) return;
    NSString *srcPath = [self.filePath copy];
    NSString *dirPath = [srcPath stringByDeletingLastPathComponent];
    NSString *ext = [srcPath pathExtension];
    NSString *fileName = ns_unique_save_as_filename(dirPath, [srcPath lastPathComponent]);

    [self dismissPanel];
    [NSApp activateIgnoringOtherApps:YES];

    NSSavePanel *sp = [NSSavePanel savePanel];
    sp.title = NS_T(@"另存录屏文件", @"Save Recording As");
    if (dirPath.length > 0) {
        sp.directoryURL = [NSURL fileURLWithPath:dirPath isDirectory:YES];
    }
    sp.nameFieldStringValue = fileName;
    if (ext.length > 0) {
        UTType *ut = [UTType typeWithFilenameExtension:ext];
        if (ut) {
            sp.allowedContentTypes = @[ut];
        }
    }
    [sp beginWithCompletionHandler:^(NSModalResponse result) {
        if (result == NSModalResponseOK && sp.URL) {
            NSFileManager *fm = [NSFileManager defaultManager];
            NSURL *dstURL = sp.URL;
            NSURL *srcURL = [NSURL fileURLWithPath:srcPath];
            if (![dstURL.path isEqualToString:srcURL.path]) {
                [fm removeItemAtURL:dstURL error:nil];
                [fm copyItemAtURL:srcURL toURL:dstURL error:nil];
            }
            [[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:@[dstURL]];
        }
    }];
}

- (void)onReveal:(id)sender {
    (void)sender;
    if (!self.filePath) return;
    NSURL *url = [NSURL fileURLWithPath:self.filePath];
    [[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:@[url]];
    [self dismissPanel];
}

- (void)onDelete:(id)sender {
    (void)sender;
    NSString *path = [self.filePath copy];
    [self dismissPanel];
    if (path) {
        [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
    }
}

@end

void ns_show_recording_done_panel(const char *file_path, const char *format_label, uint64_t elapsed_ms) {
    if (!file_path) return;
    NSString *pathStr = [NSString stringWithUTF8String:file_path];
    NSString *fmtStr = format_label ? [NSString stringWithUTF8String:format_label] : @"MP4";

    dispatch_async(dispatch_get_main_queue(), ^{
        if (gRecDoneCtrl) {
            [gRecDoneCtrl dismissPanel];
        }

        NSPoint mouseLoc = [NSEvent mouseLocation];
        NSScreen *scr = [NSScreen mainScreen] ?: [NSScreen screens].firstObject;
        for (NSScreen *s in [NSScreen screens]) {
            if (NSPointInRect(mouseLoc, s.frame)) {
                scr = s;
                break;
            }
        }
        NSRect vf = scr ? scr.visibleFrame : NSMakeRect(0, 0, 1440, 900);
        BOOL isMp4 = [[fmtStr uppercaseString] isEqualToString:@"MP4"];
        BOOL isDark = ns_is_dark_ui();

        CGFloat cardW = MIN(820.0, MAX(620.0, vf.size.width * 0.64));
        CGFloat cardH = MIN(600.0, MAX(480.0, vf.size.height * 0.72));
        CGFloat px = floor(NSMidX(vf) - cardW * 0.5);
        CGFloat py = floor(NSMidY(vf) - cardH * 0.5);

        NullShotRecDoneController *ctrl = [[NullShotRecDoneController alloc] init];
        ctrl.filePath = pathStr;
        ctrl.formatLabel = fmtStr;
        ctrl.isMp4 = isMp4;
        ctrl.darkMode = isDark;
        ctrl.totalDurationSec = MAX(0.5, (double)elapsed_ms / 1000.0);
        ctrl.lastRenderedGifIdx = -1;

        // Real native macOS standard window matching NullShot Hub 1:1 (native traffic lights 🔴🟡🟢, solid surface, full native resize & zoom!)
        NSWindowStyleMask style =
            NSWindowStyleMaskTitled |
            NSWindowStyleMaskClosable |
            NSWindowStyleMaskMiniaturizable |
            NSWindowStyleMaskResizable |
            NSWindowStyleMaskFullSizeContentView;
        NullShotEditorWindow *win = [[NullShotEditorWindow alloc]
            initWithContentRect:NSMakeRect(px, py, cardW, cardH)
                      styleMask:style
                        backing:NSBackingStoreBuffered
                          defer:NO];
        win.title = @"NullShot Recording Editor";
        win.titleVisibility = NSWindowTitleHidden;
        win.titlebarAppearsTransparent = YES;
        win.releasedWhenClosed = NO;
        win.movableByWindowBackground = YES;
        win.opaque = YES;
        win.minSize = NSMakeSize(600.0, 440.0);
        win.maxSize = NSMakeSize(4096.0, 3000.0);
        win.delegate = ctrl;

        NSColor *contentBg = isDark
            ? [NSColor colorWithSRGBRed:22.0/255.0 green:22.0/255.0 blue:24.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:248.0/255.0 green:248.0/255.0 blue:250.0/255.0 alpha:1.0];
        NSColor *cardBg = isDark
            ? [NSColor colorWithSRGBRed:34.0/255.0 green:34.0/255.0 blue:37.0/255.0 alpha:1.0]
            : [NSColor whiteColor];
        NSColor *borderCol = isDark
            ? [NSColor colorWithSRGBRed:52.0/255.0 green:52.0/255.0 blue:56.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:225.0/255.0 green:227.0/255.0 blue:232.0/255.0 alpha:1.0];
        NSColor *dividerCol = isDark
            ? [NSColor colorWithSRGBRed:46.0/255.0 green:46.0/255.0 blue:50.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:234.0/255.0 green:235.0/255.0 blue:240.0/255.0 alpha:1.0];
        NSColor *accentBlue = isDark
            ? [NSColor colorWithSRGBRed:10.0/255.0 green:132.0/255.0 blue:255.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:0.0/255.0 green:122.0/255.0 blue:255.0/255.0 alpha:1.0];
        NSColor *primaryTxt = isDark
            ? [NSColor colorWithSRGBRed:245.0/255.0 green:245.0/255.0 blue:247.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:28.0/255.0 green:28.0/255.0 blue:30.0/255.0 alpha:1.0];
        NSColor *secondaryTxt = isDark
            ? [NSColor colorWithSRGBRed:161.0/255.0 green:161.0/255.0 blue:166.0/255.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:99.0/255.0 green:99.0/255.0 blue:104.0/255.0 alpha:1.0];

        win.backgroundColor = contentBg;

        __weak NullShotRecDoneController *weakCtrl = ctrl;
        win.onEscape = ^{ [weakCtrl dismissPanel]; };
        win.onSpace = ^{ [weakCtrl togglePlay]; };

        // Clean solid root view matching NullShot Hub content_bg (ZERO muddy behind-window translucency!)
        NullShotEditorRootView *bg = [[NullShotEditorRootView alloc] initWithFrame:NSMakeRect(0, 0, cardW, cardH)];
        bg.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        bg.wantsLayer = YES;
        bg.layer.backgroundColor = contentBg.CGColor;

        // ── 1. Clean Top Header Bar (aligned with native macOS traffic lights 🔴🟡🟢 on the left!) ──
        NSTextField *badge = [NSTextField labelWithString:fmtStr];
        badge.alignment = NSTextAlignmentCenter;
        badge.font = [NSFont systemFontOfSize:10.5 weight:NSFontWeightSemibold];
        badge.textColor = accentBlue;
        badge.wantsLayer = YES;
        badge.layer.cornerRadius = 5.5;
        badge.layer.backgroundColor = [accentBlue colorWithAlphaComponent:0.12].CGColor;
        [bg addSubview:badge];

        NSTextField *titleLbl = [NSTextField labelWithString:NS_T(@"录屏预览与编辑", @"Recording Editor")];
        titleLbl.font = [NSFont systemFontOfSize:13.0 weight:NSFontWeightSemibold];
        titleLbl.textColor = primaryTxt;
        [bg addSubview:titleLbl];

        NSTextField *metaLbl = [NSTextField labelWithString:@""];
        metaLbl.alignment = NSTextAlignmentRight;
        metaLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightRegular];
        metaLbl.textColor = secondaryTxt;
        metaLbl.lineBreakMode = NSLineBreakByTruncatingHead;
        [bg addSubview:metaLbl];
        ctrl.metaLabel = metaLbl;

        NSView *topDiv = [[NSView alloc] initWithFrame:NSZeroRect];
        topDiv.wantsLayer = YES;
        topDiv.layer.backgroundColor = dividerCol.CGColor;
        [bg addSubview:topDiv];

        // ── 2. Clean Solid Timeline Card (matches NullShot Hub inset_group white card 1:1!) ──
        NSView *timelineCard = [[NSView alloc] initWithFrame:NSZeroRect];
        timelineCard.wantsLayer = YES;
        timelineCard.layer.cornerRadius = 10.0;
        timelineCard.layer.backgroundColor = cardBg.CGColor;
        timelineCard.layer.borderWidth = 0.85;
        timelineCard.layer.borderColor = borderCol.CGColor;
        [bg addSubview:timelineCard];

        NullShotUnifiedButton *playBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSZeroRect];
        playBtn.darkMode = isDark;
        playBtn.btnStyle = NullShotBtnStyleSecondary;
        playBtn.btnIcon = NullShotBtnIconPlay;
        playBtn.radius = 7.5;
        playBtn.toolTip = NS_T(@"播放 / 暂停 (Space)", @"Play / Pause (Space)");
        playBtn.target = ctrl;
        playBtn.action = @selector(onPlayPause:);
        [timelineCard addSubview:playBtn];
        ctrl.btnPlay = playBtn;

        NullShotTrimTimelineView *timeline = [[NullShotTrimTimelineView alloc] initWithFrame:NSZeroRect];
        timeline.darkMode = isDark;
        timeline.onScrub = ^(double sec, BOOL trimChanged) {
            NullShotRecDoneController *strongSelf = weakCtrl;
            if (!strongSelf) return;
            [strongSelf pausePlayback];
            [strongSelf seekToTime:sec];
            if (trimChanged) {
                [strongSelf updateTimeReadouts];
            }
        };
        [timelineCard addSubview:timeline];
        ctrl.timelineView = timeline;

        NSTextField *inLbl = [NSTextField labelWithString:@""];
        inLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.0 weight:NSFontWeightRegular];
        inLbl.textColor = secondaryTxt;
        [timelineCard addSubview:inLbl];
        ctrl.inTimeLabel = inLbl;

        NSTextField *durLbl = [NSTextField labelWithString:@""];
        durLbl.alignment = NSTextAlignmentCenter;
        durLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightMedium];
        durLbl.textColor = accentBlue;
        [timelineCard addSubview:durLbl];
        ctrl.durTimeLabel = durLbl;

        NSTextField *outLbl = [NSTextField labelWithString:@""];
        outLbl.alignment = NSTextAlignmentRight;
        outLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.0 weight:NSFontWeightRegular];
        outLbl.textColor = secondaryTxt;
        [timelineCard addSubview:outLbl];
        ctrl.outTimeLabel = outLbl;

        // ── 3. Compact Single-Row Unified Bottom Toolbar (52pt — zero sprawling 2-row whitespace!) ──
        NSView *footDiv = [[NSView alloc] initWithFrame:NSZeroRect];
        footDiv.wantsLayer = YES;
        footDiv.layer.backgroundColor = dividerCol.CGColor;
        [bg addSubview:footDiv];

        NSArray<NSString *> *qLabels = isMp4
            ? @[NS_T(@"原画", @"Original"), NS_T(@"720p", @"720p"), NS_T(@"轻量", @"Compact")]
            : @[NS_T(@"原画", @"Original"), NS_T(@"720px", @"720px"), NS_T(@"480px", @"480px")];
        NullShotSegmentedControl *qSeg = [[NullShotSegmentedControl alloc] initWithFrame:NSZeroRect];
        qSeg.darkMode = isDark;
        qSeg.labels = qLabels;
        qSeg.selectedSegment = 0;
        qSeg.onChanged = ^(NSInteger idx) {
            (void)idx;
            [weakCtrl updateTimeReadouts];
        };
        [bg addSubview:qSeg];
        ctrl.qualitySeg = qSeg;

        NullShotUnifiedButton *resetBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSZeroRect];
        resetBtn.darkMode = isDark;
        resetBtn.btnStyle = NullShotBtnStyleSecondary;
        resetBtn.btnIcon = NullShotBtnIconReset;
        resetBtn.toolTip = NS_T(@"重置裁剪区间", @"Reset trim range");
        resetBtn.target = ctrl;
        resetBtn.action = @selector(onResetTrim:);
        [bg addSubview:resetBtn];
        ctrl.btnResetTrim = resetBtn;

        NullShotUnifiedButton *applyBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSZeroRect];
        applyBtn.darkMode = isDark;
        applyBtn.btnStyle = NullShotBtnStyleSecondary;
        applyBtn.btnIcon = NullShotBtnIconTrim;
        applyBtn.btnLabel = NS_T(@"裁剪 / 压缩", @"Trim / Opt");
        applyBtn.enabled = NO;
        applyBtn.target = ctrl;
        applyBtn.action = @selector(onApplyTrim:);
        [bg addSubview:applyBtn];
        ctrl.btnApplyTrim = applyBtn;

        NSTextField *statusLbl = [NSTextField labelWithString:@""];
        statusLbl.font = [NSFont systemFontOfSize:11.0 weight:NSFontWeightMedium];
        statusLbl.textColor = secondaryTxt;
        statusLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        [bg addSubview:statusLbl];
        ctrl.statusLabel = statusLbl;

        // Compact right-side icon tools + primary Copy button (matching Screenshot Toolbar!)
        NullShotUnifiedButton *delBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSZeroRect];
        delBtn.darkMode = isDark;
        delBtn.btnStyle = NullShotBtnStyleDangerTint;
        delBtn.btnIcon = NullShotBtnIconTrash;
        delBtn.toolTip = NS_T(@"删除录屏文件", @"Delete recording");
        delBtn.target = ctrl;
        delBtn.action = @selector(onDelete:);
        [bg addSubview:delBtn];

        NullShotUnifiedButton *finderBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSZeroRect];
        finderBtn.darkMode = isDark;
        finderBtn.btnStyle = NullShotBtnStyleSecondary;
        finderBtn.btnIcon = NullShotBtnIconFinder;
        finderBtn.toolTip = NS_T(@"在访达中显示", @"Show in Finder");
        finderBtn.target = ctrl;
        finderBtn.action = @selector(onReveal:);
        [bg addSubview:finderBtn];

        NullShotUnifiedButton *saveBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSZeroRect];
        saveBtn.darkMode = isDark;
        saveBtn.btnStyle = NullShotBtnStyleSecondary;
        saveBtn.btnIcon = NullShotBtnIconSave;
        saveBtn.toolTip = NS_T(@"保存（按住 ⌥ 点击可另存为…）", @"Save (Option-click for Save As…)");
        saveBtn.target = ctrl;
        saveBtn.action = @selector(onSave:);
        [bg addSubview:saveBtn];
        ctrl.btnSave = saveBtn;

        NullShotUnifiedButton *copyBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSZeroRect];
        copyBtn.darkMode = isDark;
        copyBtn.btnStyle = NullShotBtnStylePrimary;
        copyBtn.btnIcon = NullShotBtnIconCopy;
        copyBtn.btnLabel = NS_T(@"复制", @"Copy");
        copyBtn.target = ctrl;
        copyBtn.action = @selector(onCopy:);
        [bg addSubview:copyBtn];
        ctrl.btnCopy = copyBtn;

        // ── 4. Center Large Responsive Live Video / GIF Preview Stage ──
        NullShotPreviewStageView *stage = [[NullShotPreviewStageView alloc] initWithFrame:NSZeroRect];
        stage.wantsLayer = YES;
        stage.layer.cornerRadius = 10.0;
        stage.layer.masksToBounds = YES;
        stage.layer.backgroundColor = [NSColor colorWithSRGBRed:16.0/255.0 green:17.0/255.0 blue:20.0/255.0 alpha:1.0].CGColor;
        stage.layer.borderWidth = 0.85;
        stage.layer.borderColor = borderCol.CGColor;
        stage.onTogglePlay = ^{ [weakCtrl togglePlay]; };

        AVPlayerLayer *playerLayer = [AVPlayerLayer layer];
        playerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
        [stage.layer addSublayer:playerLayer];
        stage.playerLayer = playerLayer;

        NSImageView *gifView = [[NSImageView alloc] initWithFrame:NSZeroRect];
        gifView.imageScaling = NSImageScaleProportionallyUpOrDown;
        gifView.hidden = isMp4;
        [stage addSubview:gifView];
        stage.gifImageView = gifView;

        NSView *playBadge = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 48, 48)];
        playBadge.wantsLayer = YES;
        playBadge.layer.cornerRadius = 24.0;
        playBadge.layer.backgroundColor = [NSColor colorWithCalibratedWhite:0.08 alpha:0.62].CGColor;
        playBadge.layer.borderWidth = 1.0;
        playBadge.layer.borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.25].CGColor;
        NSTextField *playGlyph = [NSTextField labelWithString:@"▶"];
        playGlyph.frame = NSMakeRect(3, 12, 44, 24);
        playGlyph.alignment = NSTextAlignmentCenter;
        playGlyph.font = [NSFont systemFontOfSize:18.0 weight:NSFontWeightMedium];
        playGlyph.textColor = [NSColor whiteColor];
        [playBadge addSubview:playGlyph];
        [stage addSubview:playBadge];
        stage.playBadge = playBadge;

        [bg addSubview:stage];
        ctrl.previewStage = stage;

        // ── Responsive Live Layout on Every Window Resize Pixel ──
        bg.onLayout = ^(NSSize sz) {
            CGFloat w = sz.width;
            CGFloat h = sz.height;
            CGFloat padX = 16.0;
            CGFloat innerW = MAX(200.0, w - padX * 2.0);
            CGFloat headerH = 38.0;
            CGFloat footerH = 52.0;

            // Header aligned cleanly with native macOS traffic lights (x = 78pt)
            CGFloat hdrY = h - headerH;
            badge.frame = NSMakeRect(78.0, hdrY + 10.0, 38.0, 19.0);
            titleLbl.frame = NSMakeRect(124.0, hdrY + 10.0, 150.0, 19.0);
            metaLbl.frame = NSMakeRect(278.0, hdrY + 11.0, MAX(60.0, w - padX - 278.0), 17.0);
            topDiv.frame = NSMakeRect(0, hdrY - 1.0, w, 1.0);

            // Compact Single-Row Bottom Toolbar (y = 0..52)
            footDiv.frame = NSMakeRect(0, footerH, w, 1.0);
            CGFloat btnY = 11.0;
            CGFloat btnH = 30.0;
            CGFloat segW = 192.0;
            qSeg.frame = NSMakeRect(padX, btnY + 1.0, segW, 28.0);
            resetBtn.frame = NSMakeRect(padX + segW + 6.0, btnY, 30.0, btnH);
            applyBtn.frame = NSMakeRect(padX + segW + 42.0, btnY, 102.0, btnH);

            CGFloat copyW = 76.0;
            copyBtn.frame = NSMakeRect(w - padX - copyW, btnY, copyW, btnH);
            saveBtn.frame = NSMakeRect(copyBtn.frame.origin.x - 6.0 - 32.0, btnY, 32.0, btnH);
            finderBtn.frame = NSMakeRect(saveBtn.frame.origin.x - 6.0 - 32.0, btnY, 32.0, btnH);
            delBtn.frame = NSMakeRect(finderBtn.frame.origin.x - 6.0 - 32.0, btnY, 32.0, btnH);

            CGFloat stX = NSMaxX(applyBtn.frame) + 10.0;
            CGFloat stW = MAX(0.0, delBtn.frame.origin.x - stX - 10.0);
            statusLbl.frame = NSMakeRect(stX, btnY + 6.0, stW, 18.0);
            statusLbl.hidden = (stW < 36.0);

            // Clean White/Dark Timeline Card above bottom bar
            CGFloat cardY = footerH + 12.0;
            CGFloat cardCardH = 88.0;
            timelineCard.frame = NSMakeRect(padX, cardY, innerW, cardCardH);

            CGFloat tcPad = 10.0;
            CGFloat playW = 36.0;
            CGFloat tlH = 50.0;
            playBtn.frame = NSMakeRect(tcPad, 10.0, playW, tlH);
            timeline.frame = NSMakeRect(tcPad + playW + 8.0, 8.0, MAX(120.0, innerW - tcPad * 2.0 - playW - 8.0), tlH + 4.0);

            CGFloat timeRowY = 64.0;
            CGFloat tlLeft = tcPad + playW + 20.0;
            CGFloat tlRight = innerW - tcPad - 14.0;
            CGFloat tlSpan = MAX(160.0, tlRight - tlLeft);
            inLbl.frame = NSMakeRect(tlLeft, timeRowY, 110.0, 16.0);
            outLbl.frame = NSMakeRect(tlRight - 110.0, timeRowY, 110.0, 16.0);
            durLbl.frame = NSMakeRect(tlLeft + 110.0, timeRowY, MAX(40.0, tlSpan - 220.0), 16.0);

            // Center Live Video / GIF Preview Stage fills all remaining space seamlessly
            CGFloat stageBottom = cardY + cardCardH + 12.0;
            CGFloat stageTop = hdrY - 13.0;
            CGFloat stageH = MAX(120.0, stageTop - stageBottom);
            stage.frame = NSMakeRect(padX, stageBottom, innerW, stageH);
            [stage layout];
        };

        win.contentView = bg;
        ctrl.panel = win;
        gRecDoneCtrl = ctrl;
        gRecDoneActiveWindow = win;

        [bg layout];
        [ctrl loadMediaAndFilmstrip];

        // Promote Accessory -> Regular while Recording Editor is open so the user can always
        // switch back via Cmd+Tab, Dock icon, or Menu Bar after switching to another app!
        BOOL promoted = NO;
        if ([NSApp activationPolicy] != NSApplicationActivationPolicyRegular) {
            gRecDonePromotedDock = YES;
            [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
            promoted = YES;
        }
        if (promoted) {
            dispatch_async(dispatch_get_main_queue(), ^{
                [NSApp unhide:nil];
                [NSApp activateIgnoringOtherApps:YES];
                [win makeKeyAndOrderFront:nil];
            });
        } else {
            [NSApp unhide:nil];
            [NSApp activateIgnoringOtherApps:YES];
            [win makeKeyAndOrderFront:nil];
        }
    });
}

// ── Native Non-Activating NSPanel Scroll Capture HUD + Click-Through Green Viewfinder Frame ──

@interface NullShotScrollFrameView : NSView
@property (nonatomic, assign) CGFloat insetPad;
@end

@implementation NullShotScrollFrameView
- (BOOL)isOpaque { return NO; }
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    [[NSColor clearColor] setFill];
    NSRectFill(self.bounds);

    CGFloat pad = self.insetPad;
    NSRect r = NSInsetRect(self.bounds, pad, pad);
    if (r.size.width < 4 || r.size.height < 4) return;

    // Unified Apple Blue crisp selection frame matching standard screenshot overlay 1:1
    NSColor *blue = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:0.95];
    [blue setStroke];
    NSBezierPath *outline = [NSBezierPath bezierPathWithRect:r];
    outline.lineWidth = 1.8;
    [outline stroke];

    // Subtle inner white hairline so the border stays crisp on dark apps too
    NSRect inner = NSInsetRect(r, 1.0, 1.0);
    if (inner.size.width > 4 && inner.size.height > 4) {
        [[NSColor colorWithCalibratedWhite:1.0 alpha:0.45] setStroke];
        NSBezierPath *hair = [NSBezierPath bezierPathWithRect:inner];
        hair.lineWidth = 0.7;
        [hair stroke];
    }
}
@end

@interface NullShotScrollHudController : NSObject
@property (nonatomic, strong) NullShotNonActivatingPanel *framePanel;
@property (nonatomic, strong) NullShotNonActivatingPanel *hudPanel;
@property (nonatomic, strong) NSTextField *titleLabel;
@property (nonatomic, strong) NSTextField *subLabel;
@property (nonatomic, strong) NullShotHudButton *autoBtn;
@property (nonatomic, assign) NsScrollHudActionCb callback;
@end

static NullShotScrollHudController *gScrollHudCtrl = nil;

@implementation NullShotScrollHudController
- (void)onToggleAuto:(id)sender {
    (void)sender;
    if (self.callback) self.callback(1);
}
- (void)onFinishCopy:(id)sender {
    (void)sender;
    if (self.callback) self.callback(2);
}
- (void)onFinishEdit:(id)sender {
    (void)sender;
    if (self.callback) self.callback(4);
}
- (void)onFinishSave:(id)sender {
    (void)sender;
    if (self.callback) self.callback(5);
}
- (void)onCancel:(id)sender {
    (void)sender;
    if (self.callback) self.callback(3);
}
@end

void ns_show_scroll_panels(
    float global_x,
    float global_y,
    float logical_w,
    float logical_h,
    bool auto_scroll,
    NsScrollHudActionCb on_action
) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gScrollHudCtrl) {
            [gScrollHudCtrl.framePanel orderOut:nil];
            [gScrollHudCtrl.hudPanel orderOut:nil];
            gScrollHudCtrl = nil;
        }
        CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
        CGFloat pad = 4.0;
        CGFloat fx = (CGFloat)global_x - pad;
        CGFloat fy = primaryH - ((CGFloat)global_y + (CGFloat)logical_h + pad);
        CGFloat fw = (CGFloat)logical_w + pad * 2.0;
        CGFloat fh = (CGFloat)logical_h + pad * 2.0;

        NullShotNonActivatingPanel *framePanel = [[NullShotNonActivatingPanel alloc]
            initWithContentRect:NSMakeRect(fx, fy, fw, fh)
                      styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        framePanel.opaque = NO;
        framePanel.backgroundColor = [NSColor clearColor];
        framePanel.hasShadow = NO;
        framePanel.ignoresMouseEvents = YES;
        framePanel.floatingPanel = YES;
        framePanel.hidesOnDeactivate = NO;
        framePanel.canHide = NO;
        framePanel.level = (NSWindowLevel)CGShieldingWindowLevel() - 1;
        framePanel.collectionBehavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary |
            NSWindowCollectionBehaviorStationary |
            NSWindowCollectionBehaviorIgnoresCycle;

        NullShotScrollFrameView *fv = [[NullShotScrollFrameView alloc] initWithFrame:NSMakeRect(0, 0, fw, fh)];
        fv.insetPad = pad;
        framePanel.contentView = fv;
        [framePanel orderFrontRegardless];

        // Unified adaptive Light/Dark macOS Frosted Pill Control Bar (matches standard capture toolbar 1:1!)
        CGFloat hudW = 536.0, hudH = 42.0;
        NSScreen *targetScr = [NSScreen mainScreen] ?: [NSScreen screens].firstObject;
        NSPoint regionCenterAppKit = NSMakePoint(
            (CGFloat)global_x + (CGFloat)logical_w * 0.5,
            primaryH - ((CGFloat)global_y + (CGFloat)logical_h * 0.5)
        );
        for (NSScreen *s in [NSScreen screens]) {
            if (NSPointInRect(regionCenterAppKit, s.frame)) {
                targetScr = s;
                break;
            }
        }
        NSRect vf = targetScr ? targetScr.visibleFrame : NSMakeRect(0, 0, 1440, 900);
        CGFloat regionBottomAppKit = primaryH - ((CGFloat)global_y + (CGFloat)logical_h);
        CGFloat hudCgX = (CGFloat)global_x;
        CGFloat hudAppKitY = regionBottomAppKit - hudH - 10.0;
        // If not enough room below the capture region (e.g. touches Dock), tuck neatly inside its bottom-left corner
        // (ScreenCaptureKit excludes NullShot's PID so the HUD never appears in the stitched image!)
        if (hudAppKitY < NSMinY(vf) + 8.0) {
            hudAppKitY = MAX(regionBottomAppKit + 10.0, NSMinY(vf) + 8.0);
            hudCgX = (CGFloat)global_x + 10.0;
        }
        CGFloat minX = NSMinX(vf) + 8.0;
        CGFloat maxX = MAX(minX, NSMaxX(vf) - hudW - 8.0);
        hudCgX = MIN(MAX(hudCgX, minX), maxX);
        CGFloat minY = NSMinY(vf) + 8.0;
        CGFloat maxY = MAX(minY, NSMaxY(vf) - hudH - 8.0);
        hudAppKitY = MIN(MAX(hudAppKitY, minY), maxY);
        CGFloat hudCgY = primaryH - (hudAppKitY + hudH);

        NullShotNonActivatingPanel *hudPanel = [[NullShotNonActivatingPanel alloc]
            initWithContentRect:NSMakeRect(hudCgX, hudAppKitY, hudW, hudH)
                      styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        hudPanel.opaque = NO;
        hudPanel.backgroundColor = [NSColor clearColor];
        hudPanel.hasShadow = YES;
        hudPanel.floatingPanel = YES;
        hudPanel.becomesKeyOnlyIfNeeded = YES;
        hudPanel.hidesOnDeactivate = NO;
        hudPanel.canHide = NO;
        hudPanel.movableByWindowBackground = YES;
        hudPanel.level = (NSWindowLevel)CGShieldingWindowLevel();
        hudPanel.collectionBehavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary |
            NSWindowCollectionBehaviorStationary |
            NSWindowCollectionBehaviorIgnoresCycle;

        BOOL isDark = ns_is_dark_ui();
        NSView *bg = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, hudW, hudH)];
        bg.wantsLayer = YES;
        bg.layer.cornerRadius = 11.0;
        bg.layer.masksToBounds = YES;
        bg.layer.backgroundColor = isDark
            ? [NSColor colorWithSRGBRed:30.0/255.0 green:30.0/255.0 blue:33.0/255.0 alpha:0.98].CGColor
            : [NSColor colorWithSRGBRed:250.0/255.0 green:250.0/255.0 blue:252.0/255.0 alpha:0.99].CGColor;
        bg.layer.borderWidth = 0.85;
        bg.layer.borderColor = isDark
            ? [NSColor colorWithSRGBRed:56.0/255.0 green:56.0/255.0 blue:62.0/255.0 alpha:1.0].CGColor
            : [NSColor colorWithSRGBRed:222.0/255.0 green:224.0/255.0 blue:230.0/255.0 alpha:1.0].CGColor;

        NSColor *accentBlue = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:1.0];
        NSColor *primaryTxt = isDark ? [NSColor whiteColor] : [NSColor colorWithCalibratedWhite:0.12 alpha:1.0];
        NSColor *secondaryTxt = isDark ? [NSColor colorWithCalibratedWhite:0.68 alpha:1.0] : [NSColor colorWithCalibratedWhite:0.45 alpha:1.0];
        NSColor *neutralBtnBg = isDark
            ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.10]
            : [NSColor colorWithCalibratedWhite:0.0 alpha:0.06];

        NSView *dot = [[NSView alloc] initWithFrame:NSMakeRect(13, 17, 8, 8)];
        dot.wantsLayer = YES;
        dot.layer.cornerRadius = 4.0;
        dot.layer.backgroundColor = accentBlue.CGColor;
        [bg addSubview:dot];

        NSTextField *titleLbl = [NSTextField labelWithString:NS_T(@"滚动长截图采集中…", @"Scroll Capturing…")];
        titleLbl.frame = NSMakeRect(28, 20, 186, 16);
        titleLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightMedium];
        titleLbl.textColor = primaryTxt;
        titleLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        [bg addSubview:titleLbl];

        NSTextField *subLbl = [NSTextField labelWithString:NS_T(@"向下滚动即可自动拼接", @"Scroll down to stitch live")];
        subLbl.frame = NSMakeRect(28, 5, 186, 14);
        subLbl.font = [NSFont systemFontOfSize:10.0];
        subLbl.textColor = secondaryTxt;
        subLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        [bg addSubview:subLbl];

        // Subtle vertical divider matching toolbar_divider
        NSView *div = [[NSView alloc] initWithFrame:NSMakeRect(220, 9, 1, 24)];
        div.wantsLayer = YES;
        div.layer.backgroundColor = isDark
            ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.12].CGColor
            : [NSColor colorWithCalibratedWhite:0.0 alpha:0.10].CGColor;
        [bg addSubview:div];

        NullShotScrollHudController *ctrl = [[NullShotScrollHudController alloc] init];
        ctrl.framePanel = framePanel;
        ctrl.hudPanel = hudPanel;
        ctrl.titleLabel = titleLbl;
        ctrl.subLabel = subLbl;
        ctrl.callback = on_action;

        NullShotHudButton *autoBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(229, 7, 78, 28)];
        autoBtn.bordered = NO;
        autoBtn.wantsLayer = YES;
        autoBtn.layer.cornerRadius = 7.0;
        autoBtn.layer.backgroundColor = auto_scroll
            ? [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:0.14].CGColor
            : neutralBtnBg.CGColor;
        autoBtn.layer.borderWidth = auto_scroll ? 0.8 : 0.0;
        autoBtn.layer.borderColor = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:0.45].CGColor;
        autoBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:(auto_scroll ? NS_T(@"自动滚:开", @"Auto: On") : NS_T(@"自动滚:关", @"Auto: Off"))
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: auto_scroll ? accentBlue : primaryTxt,
                }];
        autoBtn.target = ctrl;
        autoBtn.action = @selector(onToggleAuto:);
        [bg addSubview:autoBtn];
        ctrl.autoBtn = autoBtn;

        NullShotUnifiedButton *editBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSMakeRect(313, 7, 54, 28)];
        editBtn.darkMode = isDark;
        editBtn.btnStyle = NullShotBtnStyleSecondary;
        editBtn.btnLabel = NS_T(@"编辑", @"Edit");
        editBtn.toolTip = NS_T(@"结束滚动并进入编辑页（标注 / 打码 / 裁剪）", @"Finish and open in editor");
        editBtn.target = ctrl;
        editBtn.action = @selector(onFinishEdit:);
        [bg addSubview:editBtn];

        NullShotUnifiedButton *saveBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSMakeRect(373, 7, 32, 28)];
        saveBtn.darkMode = isDark;
        saveBtn.btnStyle = NullShotBtnStyleSecondary;
        saveBtn.btnIcon = NullShotBtnIconSave;
        saveBtn.toolTip = NS_T(@"直接保存长图到默认文件夹", @"Save directly to default folder");
        saveBtn.target = ctrl;
        saveBtn.action = @selector(onFinishSave:);
        [bg addSubview:saveBtn];

        NullShotUnifiedButton *copyBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSMakeRect(411, 7, 76, 28)];
        copyBtn.darkMode = isDark;
        copyBtn.btnStyle = NullShotBtnStylePrimary;
        copyBtn.btnIcon = NullShotBtnIconCopy;
        copyBtn.btnLabel = NS_T(@"复制", @"Copy");
        copyBtn.toolTip = NS_T(@"直接复制长图到剪贴板并退出", @"Copy directly to clipboard and finish");
        copyBtn.target = ctrl;
        copyBtn.action = @selector(onFinishCopy:);
        [bg addSubview:copyBtn];

        NullShotUnifiedButton *cancelBtn = [[NullShotUnifiedButton alloc] initWithFrame:NSMakeRect(493, 7, 32, 28)];
        cancelBtn.darkMode = isDark;
        cancelBtn.btnStyle = NullShotBtnStyleSecondary;
        cancelBtn.btnIcon = NullShotBtnIconClose;
        cancelBtn.toolTip = NS_T(@"取消滚动截图", @"Cancel scroll capture");
        cancelBtn.target = ctrl;
        cancelBtn.action = @selector(onCancel:);
        [bg addSubview:cancelBtn];

        hudPanel.contentView = bg;
        gScrollHudCtrl = ctrl;
        gScrollHudActive = YES;
        gScrollHudFrameCG = NSMakeRect(hudCgX, hudCgY, hudW, hudH);
        gScrollRegionCG = NSMakeRect((CGFloat)global_x, (CGFloat)global_y, (CGFloat)logical_w, (CGFloat)logical_h);
        gScrollNeedInitialWarp = auto_scroll ? YES : NO;
        [hudPanel orderFrontRegardless];
    });
}

void ns_update_scroll_panels(uint32_t width, uint32_t total_height, uint32_t frames, const char *status, bool auto_scroll) {
    static BOOL prevAuto = NO;
    if (auto_scroll && !prevAuto) {
        gScrollNeedInitialWarp = YES;
    }
    prevAuto = auto_scroll ? YES : NO;
    NSString *stStr = status ? [NSString stringWithUTF8String:status] : @"";
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gScrollHudCtrl) return;
        BOOL isDark = ns_is_dark_ui();
        NSColor *accentBlue = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:1.0];
        NSColor *primaryTxt = isDark ? [NSColor whiteColor] : [NSColor colorWithCalibratedWhite:0.12 alpha:1.0];
        NSColor *neutralBtnBg = isDark
            ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.10]
            : [NSColor colorWithCalibratedWhite:0.0 alpha:0.06];
        // Track current HUD frame in CG top-left coordinates (even if user dragged the HUD)
        CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
        NSRect hf = gScrollHudCtrl.hudPanel.frame;
        gScrollHudFrameCG = NSMakeRect(hf.origin.x, primaryH - (hf.origin.y + hf.size.height), hf.size.width, hf.size.height);
        gScrollHudCtrl.titleLabel.stringValue = [NSString stringWithFormat:NS_T(@"%u×%u px · 已拼 %u 段", @"%u×%u px · %u frames"), width, total_height, frames];
        gScrollHudCtrl.subLabel.stringValue = stStr;
        gScrollHudCtrl.autoBtn.layer.backgroundColor = auto_scroll
            ? [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:0.14].CGColor
            : neutralBtnBg.CGColor;
        gScrollHudCtrl.autoBtn.layer.borderWidth = auto_scroll ? 0.8 : 0.0;
        gScrollHudCtrl.autoBtn.layer.borderColor = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:0.45].CGColor;
        gScrollHudCtrl.autoBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:(auto_scroll ? NS_T(@"自动滚:开", @"Auto: On") : NS_T(@"自动滚:关", @"Auto: Off"))
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: auto_scroll ? accentBlue : primaryTxt,
                }];
    });
}

void ns_hide_scroll_panels(void) {
    gScrollHudActive = NO;
    gScrollNeedInitialWarp = NO;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gScrollHudCtrl) return;
        [gScrollHudCtrl.framePanel orderOut:nil];
        [gScrollHudCtrl.hudPanel orderOut:nil];
        gScrollHudCtrl = nil;
    });
}

// ── Native Non-Activating Countdown Badge (3-2-1 for Delayed Capture & Pre-Recording) ──

static NullShotNonActivatingPanel *gCountdownPanel = nil;
static NSTextField *gCountdownNumLbl = nil;
static NSTextField *gCountdownCapLbl = nil;

void ns_show_countdown_overlay(
    float global_x,
    float global_y,
    float logical_w,
    float logical_h,
    uint8_t seconds_left,
    const char *label
) {
    NSString *cap = label ? [NSString stringWithUTF8String:label] : NS_T(@"即将开始", @"Starting");
    dispatch_async(dispatch_get_main_queue(), ^{
        CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
        CGFloat pw = 136.0, ph = 118.0;
        CGFloat cx = (CGFloat)global_x + (CGFloat)logical_w * 0.5;
        CGFloat cy = (CGFloat)global_y + (CGFloat)logical_h * 0.5;
        CGFloat px = round(cx - pw * 0.5);
        CGFloat py = round(primaryH - (cy + ph * 0.5));

        if (!gCountdownPanel) {
            NullShotNonActivatingPanel *panel = [[NullShotNonActivatingPanel alloc]
                initWithContentRect:NSMakeRect(px, py, pw, ph)
                          styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                            backing:NSBackingStoreBuffered
                              defer:NO];
            panel.opaque = NO;
            panel.backgroundColor = [NSColor clearColor];
            panel.hasShadow = YES;
            panel.ignoresMouseEvents = YES;
            panel.floatingPanel = YES;
            panel.hidesOnDeactivate = NO;
            panel.canHide = NO;
            panel.level = (NSWindowLevel)CGShieldingWindowLevel();
            panel.collectionBehavior =
                NSWindowCollectionBehaviorCanJoinAllSpaces |
                NSWindowCollectionBehaviorFullScreenAuxiliary |
                NSWindowCollectionBehaviorStationary |
                NSWindowCollectionBehaviorIgnoresCycle;

            BOOL isDark = ns_is_dark_ui();
            NSView *bg = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, pw, ph)];
            bg.wantsLayer = YES;
            bg.layer.cornerRadius = 18.0;
            bg.layer.masksToBounds = YES;
            bg.layer.backgroundColor = isDark
                ? [NSColor colorWithSRGBRed:30.0/255.0 green:30.0/255.0 blue:33.0/255.0 alpha:0.98].CGColor
                : [NSColor colorWithSRGBRed:250.0/255.0 green:250.0/255.0 blue:252.0/255.0 alpha:0.99].CGColor;
            bg.layer.borderWidth = 0.9;
            bg.layer.borderColor = isDark
                ? [NSColor colorWithSRGBRed:56.0/255.0 green:56.0/255.0 blue:62.0/255.0 alpha:1.0].CGColor
                : [NSColor colorWithSRGBRed:222.0/255.0 green:224.0/255.0 blue:230.0/255.0 alpha:1.0].CGColor;

            NSTextField *numLbl = [NSTextField labelWithString:@"3"];
            numLbl.frame = NSMakeRect(0, 34, pw, 68);
            numLbl.alignment = NSTextAlignmentCenter;
            numLbl.font = [NSFont monospacedDigitSystemFontOfSize:56.0 weight:NSFontWeightBold];
            numLbl.textColor = isDark ? [NSColor whiteColor] : [NSColor colorWithCalibratedWhite:0.11 alpha:1.0];
            [bg addSubview:numLbl];

            NSTextField *capLbl = [NSTextField labelWithString:cap];
            capLbl.frame = NSMakeRect(6, 12, pw - 12, 18);
            capLbl.alignment = NSTextAlignmentCenter;
            capLbl.font = [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium];
            capLbl.textColor = isDark
                ? [NSColor colorWithCalibratedWhite:0.70 alpha:1.0]
                : [NSColor colorWithCalibratedWhite:0.44 alpha:1.0];
            [bg addSubview:capLbl];

            panel.contentView = bg;
            gCountdownPanel = panel;
            gCountdownNumLbl = numLbl;
            gCountdownCapLbl = capLbl;
        } else {
            [gCountdownPanel setFrame:NSMakeRect(px, py, pw, ph) display:YES];
        }
        gCountdownNumLbl.stringValue = [NSString stringWithFormat:@"%u", (unsigned)seconds_left];
        gCountdownCapLbl.stringValue = cap;
        [gCountdownPanel orderFrontRegardless];
    });
}

void ns_hide_countdown_overlay(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gCountdownPanel) {
            [gCountdownPanel orderOut:nil];
            gCountdownPanel = nil;
            gCountdownNumLbl = nil;
            gCountdownCapLbl = nil;
        }
    });
}

// ── Non-blocking NSOpenPanel strictly ABOVE fullscreen capture overlay (never freezes Mac!) ──

static BOOL gOverlayOpenPanelActive = NO;

void ns_pick_image_file_above_overlay(const char *title, NsPickFileCb on_done) {
    NSString *titleStr = title ? [NSString stringWithUTF8String:title] : @"Select PNG Image";
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gOverlayOpenPanelActive) {
            if (on_done) on_done(NULL);
            return;
        }
        gOverlayOpenPanelActive = YES;

        NSWindow *captureWin = nil;
        for (NSWindow *win in [NSApp windows]) {
            if ((win.styleMask & NSWindowStyleMaskTitled) == 0 &&
                [win.title isEqualToString:@"NullShot Capture"] &&
                win.isVisible) {
                captureWin = win;
            } else if ((win.styleMask & NSWindowStyleMaskTitled) != 0 &&
                       ![win.title isEqualToString:@"NullShot Recording Editor"] &&
                       win.isVisible) {
                [win orderOut:nil];
            }
        }

        // Temporarily lower the fullscreen capture overlay below the modal open panel
        // AND raise NSOpenPanel strictly above screen-saver level so it is 100% visible & clickable!
        if (captureWin) {
            captureWin.level = NSFloatingWindowLevel;
        }

        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.title = titleStr;
        panel.canChooseFiles = YES;
        panel.canChooseDirectories = NO;
        panel.allowsMultipleSelection = NO;
        panel.allowedContentTypes = @[UTTypePNG, UTTypeJPEG];
        panel.level = NSScreenSaverWindowLevel + 2;
        panel.collectionBehavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary;

        [NSApp activateIgnoringOtherApps:YES];
        [panel beginWithCompletionHandler:^(NSModalResponse result) {
            gOverlayOpenPanelActive = NO;
            if (captureWin && captureWin.isVisible) {
                captureWin.level = NSScreenSaverWindowLevel;
                [captureWin makeKeyAndOrderFront:nil];
            }
            if (on_done) {
                if (result == NSModalResponseOK && panel.URL) {
                    on_done([panel.URL.path UTF8String]);
                } else {
                    on_done(NULL);
                }
            }
        }];
        [panel makeKeyAndOrderFront:nil];
    });
}
