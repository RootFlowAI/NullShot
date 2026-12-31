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

static void ns_bring_main_windows_front(void) {
    [NSApp unhide:nil];
    [NSApp activateIgnoringOtherApps:YES];
    for (NSWindow *win in [NSApp windows]) {
        if ((win.styleMask & NSWindowStyleMaskTitled) != 0) {
            win.alphaValue = 1.0;
            [win deminiaturize:nil];
            [win makeKeyAndOrderFront:nil];
        }
    }
}

void ns_set_dock_icon_visible(bool visible) {
    dispatch_async(dispatch_get_main_queue(), ^{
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
@property (nonatomic, strong) NullShotHudButton *pauseBtn;
@property (nonatomic, strong) NullShotHudButton *stopBtn;
@property (nonatomic, strong) NSColor *primaryTextColor;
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

        // 2. Unified adaptive Light/Dark macOS Frosted Pill Control Bar (matches Scroll Capture & Screenshot UI 1:1!)
        CGFloat hudW = 376.0;
        CGFloat hudH = 42.0;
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
        // If not enough room below the recording region (e.g. touches Dock), tuck neatly inside bottom-left
        // (ScreenCaptureKit excludes NullShot's PID so the HUD never appears in the recording!)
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
        NSVisualEffectView *bg = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, hudW, hudH)];
        bg.material = NSVisualEffectMaterialPopover;
        bg.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        bg.state = NSVisualEffectStateActive;
        bg.wantsLayer = YES;
        bg.layer.cornerRadius = 11.0;
        bg.layer.masksToBounds = YES;
        bg.layer.backgroundColor = isDark
            ? [NSColor colorWithCalibratedRed:0.13 green:0.14 blue:0.16 alpha:0.88].CGColor
            : [NSColor colorWithCalibratedRed:0.99 green:0.99 blue:1.00 alpha:0.92].CGColor;
        bg.layer.borderWidth = 0.8;
        bg.layer.borderColor = isDark
            ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.14].CGColor
            : [NSColor colorWithCalibratedWhite:0.0 alpha:0.11].CGColor;

        NSColor *primaryTxt = isDark ? [NSColor whiteColor] : [NSColor colorWithCalibratedWhite:0.12 alpha:1.0];
        NSColor *secondaryTxt = isDark ? [NSColor colorWithCalibratedWhite:0.68 alpha:1.0] : [NSColor colorWithCalibratedWhite:0.45 alpha:1.0];
        NSColor *neutralBtnBg = isDark
            ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.10]
            : [NSColor colorWithCalibratedWhite:0.0 alpha:0.06];
        NSColor *appleRed = [NSColor colorWithSRGBRed:1.00 green:0.23 blue:0.19 alpha:1.0];
        ctrl.primaryTextColor = primaryTxt;

        // Recording status dot
        NSView *dot = [[NSView alloc] initWithFrame:NSMakeRect(14, 17, 8, 8)];
        dot.wantsLayer = YES;
        dot.layer.cornerRadius = 4.0;
        dot.layer.backgroundColor = appleRed.CGColor;
        [bg addSubview:dot];
        ctrl.dotView = dot;

        // Monospace timer
        NSTextField *timeLbl = [NSTextField labelWithString:@"00:00"];
        timeLbl.frame = NSMakeRect(28, 11, 52, 20);
        timeLbl.font = [NSFont monospacedDigitSystemFontOfSize:13.5 weight:NSFontWeightSemibold];
        timeLbl.textColor = primaryTxt;
        [bg addSubview:timeLbl];
        ctrl.timeLabel = timeLbl;

        // Format + frame count + clean text badges (zero emoji)
        NSTextField *metaLbl = [NSTextField labelWithString:[NSString stringWithFormat:@"%@ · 0f%@", fmtStr, suffix]];
        metaLbl.frame = NSMakeRect(82, 13, 142, 16);
        metaLbl.font = [NSFont systemFontOfSize:11.0 weight:NSFontWeightRegular];
        metaLbl.textColor = secondaryTxt;
        metaLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        [bg addSubview:metaLbl];
        ctrl.metaLabel = metaLbl;

        // Subtle vertical divider matching toolbar_divider
        NSView *div = [[NSView alloc] initWithFrame:NSMakeRect(232, 9, 1, 24)];
        div.wantsLayer = YES;
        div.layer.backgroundColor = isDark
            ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.12].CGColor
            : [NSColor colorWithCalibratedWhite:0.0 alpha:0.10].CGColor;
        [bg addSubview:div];

        // Pause / Resume button
        NullShotHudButton *pauseBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(242, 7, 58, 28)];
        pauseBtn.bordered = NO;
        pauseBtn.wantsLayer = YES;
        pauseBtn.layer.cornerRadius = 7.0;
        pauseBtn.layer.backgroundColor = neutralBtnBg.CGColor;
        pauseBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"暂停", @"Pause")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: primaryTxt,
                }];
        pauseBtn.target = ctrl;
        pauseBtn.action = @selector(onTogglePause:);
        [bg addSubview:pauseBtn];
        ctrl.pauseBtn = pauseBtn;

        // Stop button
        NullShotHudButton *stopBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(306, 7, 60, 28)];
        stopBtn.bordered = NO;
        stopBtn.wantsLayer = YES;
        stopBtn.layer.cornerRadius = 7.0;
        stopBtn.layer.backgroundColor = appleRed.CGColor;
        stopBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"停止", @"Stop")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightSemibold],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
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
            : [NSColor colorWithSRGBRed:1.00 green:0.23 blue:0.19 alpha:1.0].CGColor;
        NSColor *txtCol = gRecHudCtrl.primaryTextColor ?: [NSColor whiteColor];
        gRecHudCtrl.pauseBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:(is_paused ? NS_T(@"继续", @"Resume") : NS_T(@"暂停", @"Pause"))
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: txtCol,
                }];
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

// ── Unified Spacious Post-Recording Preview & Filmstrip Trim Editor ──

@interface NullShotEditorPanel : NSPanel
@property (nonatomic, copy) void (^onEscape)(void);
@property (nonatomic, copy) void (^onSpace)(void);
@end

@implementation NullShotEditorPanel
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

@end

@interface NullShotRecDoneController : NSObject {
    CGImageSourceRef _gifSource;
}
@property (nonatomic, strong) NullShotEditorPanel *panel;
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
@property (nonatomic, strong) NullShotHudButton *btnPlay;
@property (nonatomic, strong) NullShotHudButton *btnCopy;
@property (nonatomic, strong) NullShotHudButton *btnApplyTrim;
@property (nonatomic, strong) NullShotHudButton *btnResetTrim;
@property (nonatomic, strong) NSSegmentedControl *qualitySeg;
@property (nonatomic, strong) NSTextField *metaLabel;
@property (nonatomic, strong) NSTextField *inTimeLabel;
@property (nonatomic, strong) NSTextField *durTimeLabel;
@property (nonatomic, strong) NSTextField *outTimeLabel;
@property (nonatomic, strong) NSTextField *statusLabel;
@end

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

- (void)dismissPanel {
    [self teardownMedia];
    if (self.panel) {
        [self.panel orderOut:nil];
        self.panel = nil;
    }
    if (gRecDoneCtrl == self) {
        gRecDoneCtrl = nil;
    }
}

- (void)updatePlayButtonUI {
    NSColor *txtCol = self.darkMode ? [NSColor whiteColor] : [NSColor colorWithCalibratedWhite:0.12 alpha:1.0];
    self.btnPlay.attributedTitle = [[NSAttributedString alloc]
        initWithString:(self.isPlaying ? @"❚❚" : @"▶")
            attributes:@{
                NSFontAttributeName: [NSFont systemFontOfSize:13.0 weight:NSFontWeightSemibold],
                NSForegroundColorAttributeName: txtCol,
            }];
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
    self.btnResetTrim.enabled = trimmed;
    self.btnResetTrim.alphaValue = trimmed ? 1.0 : 0.42;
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

- (void)onApplyTrim:(id)sender {
    (void)sender;
    if (!self.filePath || self.totalDurationSec <= 0.25) return;
    double st = self.timelineView.inTime;
    double en = self.timelineView.outTime;
    if (en - st < 0.2) return;

    NSInteger qMode = self.qualitySeg ? self.qualitySeg.selectedSegment : 0;
    BOOL hasTrim = (st > 0.05 || en < self.totalDurationSec - 0.05);
    BOOL hasCompress = (qMode != 0);
    if (!hasTrim && !hasCompress) {
        self.statusLabel.textColor = self.darkMode
            ? [NSColor colorWithCalibratedWhite:0.72 alpha:1.0]
            : [NSColor colorWithCalibratedWhite:0.42 alpha:1.0];
        self.statusLabel.stringValue = NS_T(@"请先拖动蓝柄裁剪或选择压缩档位", @"Drag blue handles or pick a quality preset");
        return;
    }

    [self pausePlayback];
    NSString *srcPath = [self.filePath copy];
    unsigned long long oldBytes = [[[NSFileManager defaultManager] attributesOfItemAtPath:srcPath error:nil] fileSize];

    NSColor *accentBlue = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:1.0];
    self.btnApplyTrim.enabled = NO;
    self.statusLabel.textColor = accentBlue;
    self.statusLabel.stringValue = NS_T(@"正在处理视频…", @"Processing…");
    self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
        initWithString:NS_T(@"处理中…", @"Working…")
            attributes:@{
                NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                NSForegroundColorAttributeName: accentBlue,
            }];

    // Release active playback handles before overwriting srcPath
    [self teardownMedia];

    if (!self.isMp4) {
        NSString *tmpPath = [srcPath stringByAppendingString:@".opt.gif"];
        [[NSFileManager defaultManager] removeItemAtPath:tmpPath error:nil];
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            double newDur = MAX(0.25, en - st);
            BOOL ok = ns_process_gif_trim_compress(srcPath, tmpPath, st, en, qMode, &newDur);
            dispatch_async(dispatch_get_main_queue(), ^{
                self.btnApplyTrim.enabled = YES;
                NSFileManager *fm = [NSFileManager defaultManager];
                if (ok && [fm fileExistsAtPath:tmpPath]) {
                    [fm removeItemAtPath:srcPath error:nil];
                    [fm moveItemAtPath:tmpPath toPath:srcPath error:nil];
                    unsigned long long newBytes = [[fm attributesOfItemAtPath:srcPath error:nil] fileSize];
                    self.qualitySeg.selectedSegment = 0;
                    [self loadMediaAndFilmstrip];
                    self.statusLabel.textColor = [NSColor colorWithSRGBRed:0.13 green:0.70 blue:0.41 alpha:1.0];
                    self.statusLabel.stringValue = [NSString stringWithFormat:NS_T(@"已完成 · %@ → %@ ✓", @"Done · %@ → %@ ✓"),
                        ns_format_bytes(oldBytes), ns_format_bytes(newBytes)];
                } else {
                    [fm removeItemAtPath:tmpPath error:nil];
                    [self loadMediaAndFilmstrip];
                    self.statusLabel.textColor = [NSColor colorWithSRGBRed:1.00 green:0.23 blue:0.19 alpha:1.0];
                    self.statusLabel.stringValue = NS_T(@"GIF 处理失败", @"GIF processing failed");
                }
                self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
                    initWithString:NS_T(@"应用裁剪 / 压缩", @"Apply Trim / Opt")
                        attributes:@{
                            NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                            NSForegroundColorAttributeName: accentBlue,
                        }];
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
            self.btnApplyTrim.enabled = YES;
            if (exporter.status == AVAssetExportSessionStatusCompleted) {
                NSFileManager *fm = [NSFileManager defaultManager];
                [fm removeItemAtPath:srcPath error:nil];
                [fm moveItemAtPath:tmpPath toPath:srcPath error:nil];
                unsigned long long newBytes = [[fm attributesOfItemAtPath:srcPath error:nil] fileSize];
                self.qualitySeg.selectedSegment = 0;
                [self loadMediaAndFilmstrip];
                self.statusLabel.textColor = [NSColor colorWithSRGBRed:0.13 green:0.70 blue:0.41 alpha:1.0];
                self.statusLabel.stringValue = [NSString stringWithFormat:NS_T(@"已完成 · %@ → %@ ✓", @"Done · %@ → %@ ✓"),
                    ns_format_bytes(oldBytes), ns_format_bytes(newBytes)];
            } else {
                [[NSFileManager defaultManager] removeItemAtPath:tmpPath error:nil];
                [self loadMediaAndFilmstrip];
                self.statusLabel.textColor = [NSColor colorWithSRGBRed:1.00 green:0.23 blue:0.19 alpha:1.0];
                self.statusLabel.stringValue = NS_T(@"处理失败（片段过短或格式受限）", @"Processing failed");
            }
            self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
                initWithString:NS_T(@"应用裁剪 / 压缩", @"Apply Trim / Opt")
                    attributes:@{
                        NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                        NSForegroundColorAttributeName: accentBlue,
                    }];
        });
    }];
}

- (void)onCopy:(id)sender {
    (void)sender;
    if (!self.filePath) return;
    if (ns_copy_file_to_clipboard([self.filePath UTF8String])) {
        self.btnCopy.layer.backgroundColor = [NSColor colorWithSRGBRed:0.13 green:0.70 blue:0.41 alpha:1.0].CGColor;
        self.btnCopy.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"已复制 ✓", @"Copied ✓")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.5 weight:NSFontWeightSemibold],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.85 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            [self dismissPanel];
        });
    }
}

- (void)onSaveAs:(id)sender {
    (void)sender;
    if (!self.filePath) return;
    NSString *srcPath = [self.filePath copy];
    NSString *ext = [srcPath pathExtension];
    NSString *fileName = [srcPath lastPathComponent];

    [self dismissPanel];
    [NSApp activateIgnoringOtherApps:YES];

    NSSavePanel *sp = [NSSavePanel savePanel];
    sp.title = NS_T(@"保存录屏文件", @"Save Recording");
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
                if (![fm moveItemAtURL:srcURL toURL:dstURL error:nil]) {
                    [fm copyItemAtURL:srcURL toURL:dstURL error:nil];
                }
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

        // Pick screen containing mouse cursor so editor opens right where user is looking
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

        CGFloat cardW = MIN(720.0, MAX(560.0, vf.size.width - 80.0));
        CGFloat cardH = MIN(564.0, MAX(460.0, vf.size.height - 72.0));
        CGFloat px = floor(NSMidX(vf) - cardW * 0.5);
        CGFloat py = floor(NSMidY(vf) - cardH * 0.5);

        NullShotRecDoneController *ctrl = [[NullShotRecDoneController alloc] init];
        ctrl.filePath = pathStr;
        ctrl.formatLabel = fmtStr;
        ctrl.isMp4 = isMp4;
        ctrl.darkMode = isDark;
        ctrl.totalDurationSec = MAX(0.5, (double)elapsed_ms / 1000.0);
        ctrl.lastRenderedGifIdx = -1;

        NullShotEditorPanel *panel = [[NullShotEditorPanel alloc]
            initWithContentRect:NSMakeRect(px, py, cardW, cardH)
                      styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        panel.opaque = NO;
        panel.backgroundColor = [NSColor clearColor];
        panel.hasShadow = YES;
        panel.floatingPanel = YES;
        panel.becomesKeyOnlyIfNeeded = NO;
        panel.hidesOnDeactivate = NO;
        panel.canHide = NO;
        panel.movableByWindowBackground = YES;
        panel.level = NSFloatingWindowLevel;
        panel.collectionBehavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary;

        __weak NullShotRecDoneController *weakCtrl = ctrl;
        panel.onEscape = ^{ [weakCtrl dismissPanel]; };
        panel.onSpace = ^{ [weakCtrl togglePlay]; };

        // Unified adaptive Light/Dark macOS Frosted Glass Surface (matches Hub & Capture UI 1:1!)
        NSVisualEffectView *bg = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, cardW, cardH)];
        bg.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        bg.material = NSVisualEffectMaterialPopover;
        bg.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        bg.state = NSVisualEffectStateActive;
        bg.wantsLayer = YES;
        bg.layer.cornerRadius = 14.0;
        bg.layer.masksToBounds = YES;
        bg.layer.backgroundColor = isDark
            ? [NSColor colorWithCalibratedRed:0.12 green:0.13 blue:0.15 alpha:0.95].CGColor
            : [NSColor colorWithCalibratedRed:0.99 green:0.99 blue:1.00 alpha:0.96].CGColor;
        bg.layer.borderWidth = 0.9;
        bg.layer.borderColor = isDark
            ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.15].CGColor
            : [NSColor colorWithCalibratedWhite:0.0 alpha:0.12].CGColor;

        NSColor *accentBlue = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:1.0];
        NSColor *primaryTxt = isDark ? [NSColor whiteColor] : [NSColor colorWithCalibratedWhite:0.11 alpha:1.0];
        NSColor *secondaryTxt = isDark ? [NSColor colorWithCalibratedWhite:0.68 alpha:1.0] : [NSColor colorWithCalibratedWhite:0.45 alpha:1.0];
        NSColor *dividerCol = isDark ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.10] : [NSColor colorWithCalibratedWhite:0.0 alpha:0.09];
        NSColor *neutralBtnBg = isDark ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.10] : [NSColor colorWithCalibratedWhite:0.0 alpha:0.06];
        NSColor *neutralBtnBorder = isDark ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.12] : [NSColor colorWithCalibratedWhite:0.0 alpha:0.10];

        CGFloat padX = 18.0;
        CGFloat innerW = cardW - padX * 2.0;

        // ── 1. Top Header Bar (48pt) ──
        CGFloat hdrY = cardH - 46.0;
        NSTextField *badge = [NSTextField labelWithString:fmtStr];
        badge.frame = NSMakeRect(padX, hdrY + 8.0, 40.0, 20.0);
        badge.alignment = NSTextAlignmentCenter;
        badge.font = [NSFont systemFontOfSize:10.5 weight:NSFontWeightSemibold];
        badge.textColor = accentBlue;
        badge.wantsLayer = YES;
        badge.layer.cornerRadius = 6.0;
        badge.layer.backgroundColor = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:0.13].CGColor;
        [bg addSubview:badge];

        NSTextField *titleLbl = [NSTextField labelWithString:NS_T(@"录屏预览与编辑", @"Recording Preview & Trim")];
        titleLbl.frame = NSMakeRect(padX + 48.0, hdrY + 8.0, 200.0, 20.0);
        titleLbl.font = [NSFont systemFontOfSize:14.0 weight:NSFontWeightSemibold];
        titleLbl.textColor = primaryTxt;
        [bg addSubview:titleLbl];

        NSTextField *metaLbl = [NSTextField labelWithString:@""];
        metaLbl.frame = NSMakeRect(padX + 216.0, hdrY + 10.0, innerW - 252.0, 17.0);
        metaLbl.alignment = NSTextAlignmentRight;
        metaLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightRegular];
        metaLbl.textColor = secondaryTxt;
        [bg addSubview:metaLbl];
        ctrl.metaLabel = metaLbl;

        NullShotHudButton *closeBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(cardW - padX - 24.0, hdrY + 6.0, 24.0, 24.0)];
        closeBtn.bordered = NO;
        closeBtn.wantsLayer = YES;
        closeBtn.layer.cornerRadius = 12.0;
        closeBtn.layer.backgroundColor = neutralBtnBg.CGColor;
        closeBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:@"×"
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:15.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: secondaryTxt,
                }];
        closeBtn.target = ctrl;
        closeBtn.action = @selector(onClose:);
        [bg addSubview:closeBtn];

        NSView *topDiv = [[NSView alloc] initWithFrame:NSMakeRect(0, cardH - 48.0, cardW, 1.0)];
        topDiv.wantsLayer = YES;
        topDiv.layer.backgroundColor = dividerCol.CGColor;
        [bg addSubview:topDiv];

        // ── 2. Bottom Two-Row Action & Trim Bar (98pt total) ──
        CGFloat footerH = 98.0;
        NSView *footDiv = [[NSView alloc] initWithFrame:NSMakeRect(0, footerH, cardW, 1.0)];
        footDiv.wantsLayer = YES;
        footDiv.layer.backgroundColor = dividerCol.CGColor;
        [bg addSubview:footDiv];

        // Row 1 (y = 56..86): Quality Preset + Status + Reset + Apply Trim/Optimize
        NSArray<NSString *> *qLabels = isMp4
            ? @[NS_T(@"原画无损", @"Lossless"), NS_T(@"高清 720p", @"720p"), NS_T(@"轻量分享", @"Compact")]
            : @[NS_T(@"原画裁剪", @"Original"), NS_T(@"标准 720px", @"720px"), NS_T(@"轻量 480px", @"480px")];
        NSSegmentedControl *qSeg = [NSSegmentedControl segmentedControlWithLabels:qLabels
                                                                   trackingMode:NSSegmentSwitchTrackingSelectOne
                                                                         target:nil
                                                                         action:nil];
        qSeg.frame = NSMakeRect(padX, 58.0, 246.0, 26.0);
        qSeg.selectedSegment = 0;
        qSeg.controlSize = NSControlSizeRegular;
        [bg addSubview:qSeg];
        ctrl.qualitySeg = qSeg;

        NullShotHudButton *applyBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(cardW - padX - 122.0, 57.0, 122.0, 28.0)];
        applyBtn.bordered = NO;
        applyBtn.wantsLayer = YES;
        applyBtn.layer.cornerRadius = 7.0;
        applyBtn.layer.backgroundColor = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:0.13].CGColor;
        applyBtn.layer.borderWidth = 0.8;
        applyBtn.layer.borderColor = [NSColor colorWithSRGBRed:0.0 green:0.478 blue:1.0 alpha:0.45].CGColor;
        applyBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"应用裁剪 / 压缩", @"Apply Trim / Opt")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: accentBlue,
                }];
        applyBtn.target = ctrl;
        applyBtn.action = @selector(onApplyTrim:);
        [bg addSubview:applyBtn];
        ctrl.btnApplyTrim = applyBtn;

        NullShotHudButton *resetBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(cardW - padX - 122.0 - 62.0, 57.0, 54.0, 28.0)];
        resetBtn.bordered = NO;
        resetBtn.wantsLayer = YES;
        resetBtn.layer.cornerRadius = 7.0;
        resetBtn.layer.backgroundColor = neutralBtnBg.CGColor;
        resetBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"重置", @"Reset")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightRegular],
                    NSForegroundColorAttributeName: primaryTxt,
                }];
        resetBtn.target = ctrl;
        resetBtn.action = @selector(onResetTrim:);
        [bg addSubview:resetBtn];
        ctrl.btnResetTrim = resetBtn;

        NSTextField *statusLbl = [NSTextField labelWithString:@""];
        statusLbl.frame = NSMakeRect(padX + 256.0, 62.0, MAX(40.0, cardW - padX * 2.0 - 256.0 - 190.0), 18.0);
        statusLbl.font = [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium];
        statusLbl.textColor = secondaryTxt;
        statusLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        [bg addSubview:statusLbl];
        ctrl.statusLabel = statusLbl;

        // Row 2 (y = 14..46): [删除] [访达中显示]        [另存为…] [复制文件]
        NullShotHudButton *delBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(padX, 14.0, 58.0, 32.0)];
        delBtn.bordered = NO;
        delBtn.wantsLayer = YES;
        delBtn.layer.cornerRadius = 8.0;
        delBtn.layer.backgroundColor = [NSColor colorWithSRGBRed:1.00 green:0.23 blue:0.19 alpha:0.12].CGColor;
        delBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"删除", @"Delete")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor colorWithSRGBRed:0.95 green:0.26 blue:0.22 alpha:1.0],
                }];
        delBtn.target = ctrl;
        delBtn.action = @selector(onDelete:);
        [bg addSubview:delBtn];

        NullShotHudButton *finderBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(padX + 66.0, 14.0, 96.0, 32.0)];
        finderBtn.bordered = NO;
        finderBtn.wantsLayer = YES;
        finderBtn.layer.cornerRadius = 8.0;
        finderBtn.layer.backgroundColor = neutralBtnBg.CGColor;
        finderBtn.layer.borderWidth = 0.7;
        finderBtn.layer.borderColor = neutralBtnBorder.CGColor;
        finderBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"在访达中显示", @"Show in Finder")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: primaryTxt,
                }];
        finderBtn.target = ctrl;
        finderBtn.action = @selector(onReveal:);
        [bg addSubview:finderBtn];

        NullShotHudButton *copyBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(cardW - padX - 104.0, 14.0, 104.0, 32.0)];
        copyBtn.bordered = NO;
        copyBtn.wantsLayer = YES;
        copyBtn.layer.cornerRadius = 8.0;
        copyBtn.layer.backgroundColor = accentBlue.CGColor;
        copyBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"复制文件", @"Copy File")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.5 weight:NSFontWeightSemibold],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        copyBtn.target = ctrl;
        copyBtn.action = @selector(onCopy:);
        [bg addSubview:copyBtn];
        ctrl.btnCopy = copyBtn;

        NullShotHudButton *saveBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(cardW - padX - 104.0 - 94.0, 14.0, 86.0, 32.0)];
        saveBtn.bordered = NO;
        saveBtn.wantsLayer = YES;
        saveBtn.layer.cornerRadius = 8.0;
        saveBtn.layer.backgroundColor = neutralBtnBg.CGColor;
        saveBtn.layer.borderWidth = 0.7;
        saveBtn.layer.borderColor = neutralBtnBorder.CGColor;
        saveBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"另存为…", @"Save As…")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: primaryTxt,
                }];
        saveBtn.target = ctrl;
        saveBtn.action = @selector(onSaveAs:);
        [bg addSubview:saveBtn];

        // ── 3. Visual Filmstrip Timeline & Dual-Handle Trimmer (footerH + 12 .. + 96) ──
        CGFloat tlY = footerH + 12.0;
        CGFloat tlH = 54.0;
        CGFloat playW = 40.0;

        NullShotHudButton *playBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(padX, tlY + 4.0, playW, tlH - 8.0)];
        playBtn.bordered = NO;
        playBtn.wantsLayer = YES;
        playBtn.layer.cornerRadius = 8.0;
        playBtn.layer.backgroundColor = neutralBtnBg.CGColor;
        playBtn.layer.borderWidth = 0.7;
        playBtn.layer.borderColor = neutralBtnBorder.CGColor;
        playBtn.target = ctrl;
        playBtn.action = @selector(onPlayPause:);
        [bg addSubview:playBtn];
        ctrl.btnPlay = playBtn;

        NullShotTrimTimelineView *timeline = [[NullShotTrimTimelineView alloc]
            initWithFrame:NSMakeRect(padX + playW + 8.0, tlY, innerW - playW - 8.0, tlH)];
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
        [bg addSubview:timeline];
        ctrl.timelineView = timeline;

        // Crisp timestamp readout right above filmstrip
        CGFloat timeRowY = tlY + tlH + 4.0;
        NSTextField *inLbl = [NSTextField labelWithString:@""];
        inLbl.frame = NSMakeRect(padX + playW + 20.0, timeRowY, 140.0, 16.0);
        inLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.0 weight:NSFontWeightRegular];
        inLbl.textColor = secondaryTxt;
        [bg addSubview:inLbl];
        ctrl.inTimeLabel = inLbl;

        NSTextField *durLbl = [NSTextField labelWithString:@""];
        durLbl.frame = NSMakeRect(padX + playW + 140.0, timeRowY, innerW - playW - 280.0, 16.0);
        durLbl.alignment = NSTextAlignmentCenter;
        durLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightMedium];
        durLbl.textColor = accentBlue;
        [bg addSubview:durLbl];
        ctrl.durTimeLabel = durLbl;

        NSTextField *outLbl = [NSTextField labelWithString:@""];
        outLbl.frame = NSMakeRect(cardW - padX - 154.0, timeRowY, 140.0, 16.0);
        outLbl.alignment = NSTextAlignmentRight;
        outLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.0 weight:NSFontWeightRegular];
        outLbl.textColor = secondaryTxt;
        [bg addSubview:outLbl];
        ctrl.outTimeLabel = outLbl;

        // ── 4. Center Large Live Video / GIF Preview Stage ──
        CGFloat stageBottom = timeRowY + 24.0;
        CGFloat stageTop = cardH - 48.0 - 12.0;
        CGFloat stageH = MAX(180.0, stageTop - stageBottom);
        NullShotPreviewStageView *stage = [[NullShotPreviewStageView alloc]
            initWithFrame:NSMakeRect(padX, stageBottom, innerW, stageH)];
        stage.wantsLayer = YES;
        stage.layer.cornerRadius = 10.0;
        stage.layer.masksToBounds = YES;
        stage.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.06 green:0.07 blue:0.09 alpha:1.0].CGColor;
        stage.layer.borderWidth = 0.8;
        stage.layer.borderColor = dividerCol.CGColor;
        stage.onTogglePlay = ^{ [weakCtrl togglePlay]; };

        AVPlayerLayer *playerLayer = [AVPlayerLayer layer];
        playerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
        playerLayer.frame = stage.bounds;
        [stage.layer addSublayer:playerLayer];
        stage.playerLayer = playerLayer;

        NSImageView *gifView = [[NSImageView alloc] initWithFrame:stage.bounds];
        gifView.imageScaling = NSImageScaleProportionallyUpOrDown;
        gifView.hidden = isMp4;
        [stage addSubview:gifView];
        stage.gifImageView = gifView;

        // Subtle centered play indicator badge (hidden while playing)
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
        [stage layout];

        [bg addSubview:stage];
        ctrl.previewStage = stage;

        panel.contentView = bg;
        ctrl.panel = panel;
        gRecDoneCtrl = ctrl;

        [ctrl loadMediaAndFilmstrip];
        [panel orderFrontRegardless];
        [panel makeKeyWindow];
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
- (void)onFinish:(id)sender {
    (void)sender;
    if (self.callback) self.callback(2);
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
        CGFloat hudW = 466.0, hudH = 42.0;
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
        NSVisualEffectView *bg = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, hudW, hudH)];
        bg.material = NSVisualEffectMaterialPopover;
        bg.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        bg.state = NSVisualEffectStateActive;
        bg.wantsLayer = YES;
        bg.layer.cornerRadius = 11.0;
        bg.layer.masksToBounds = YES;
        bg.layer.backgroundColor = isDark
            ? [NSColor colorWithCalibratedRed:0.13 green:0.14 blue:0.16 alpha:0.88].CGColor
            : [NSColor colorWithCalibratedRed:0.99 green:0.99 blue:1.00 alpha:0.92].CGColor;
        bg.layer.borderWidth = 0.8;
        bg.layer.borderColor = isDark
            ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.14].CGColor
            : [NSColor colorWithCalibratedWhite:0.0 alpha:0.11].CGColor;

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
        titleLbl.frame = NSMakeRect(28, 20, 202, 16);
        titleLbl.font = [NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightMedium];
        titleLbl.textColor = primaryTxt;
        [bg addSubview:titleLbl];

        NSTextField *subLbl = [NSTextField labelWithString:NS_T(@"向下滚动即可自动拼接", @"Scroll down to stitch live")];
        subLbl.frame = NSMakeRect(28, 5, 202, 14);
        subLbl.font = [NSFont systemFontOfSize:10.0];
        subLbl.textColor = secondaryTxt;
        [bg addSubview:subLbl];

        // Subtle vertical divider matching toolbar_divider
        NSView *div = [[NSView alloc] initWithFrame:NSMakeRect(236, 9, 1, 24)];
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

        NullShotHudButton *autoBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(246, 7, 82, 28)];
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

        NullShotHudButton *doneBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(334, 7, 64, 28)];
        doneBtn.bordered = NO;
        doneBtn.wantsLayer = YES;
        doneBtn.layer.cornerRadius = 7.0;
        doneBtn.layer.backgroundColor = accentBlue.CGColor;
        doneBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"完成", @"Done")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightSemibold],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        doneBtn.target = ctrl;
        doneBtn.action = @selector(onFinish:);
        [bg addSubview:doneBtn];

        NullShotHudButton *cancelBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(404, 7, 52, 28)];
        cancelBtn.bordered = NO;
        cancelBtn.wantsLayer = YES;
        cancelBtn.layer.cornerRadius = 7.0;
        cancelBtn.layer.backgroundColor = neutralBtnBg.CGColor;
        cancelBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"取消", @"Cancel")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: secondaryTxt,
                }];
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
            NSVisualEffectView *bg = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, pw, ph)];
            bg.material = NSVisualEffectMaterialPopover;
            bg.blendingMode = NSVisualEffectBlendingModeBehindWindow;
            bg.state = NSVisualEffectStateActive;
            bg.wantsLayer = YES;
            bg.layer.cornerRadius = 18.0;
            bg.layer.masksToBounds = YES;
            bg.layer.backgroundColor = isDark
                ? [NSColor colorWithCalibratedRed:0.13 green:0.14 blue:0.16 alpha:0.90].CGColor
                : [NSColor colorWithCalibratedRed:0.99 green:0.99 blue:1.00 alpha:0.94].CGColor;
            bg.layer.borderWidth = 0.9;
            bg.layer.borderColor = isDark
                ? [NSColor colorWithCalibratedWhite:1.0 alpha:0.15].CGColor
                : [NSColor colorWithCalibratedWhite:0.0 alpha:0.11].CGColor;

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
