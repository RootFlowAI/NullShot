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
                } else if ([win.title hasPrefix:@"NullShot Pin Unlock #"]) {
                    // Always clickable & strictly above the click-through pin so user can exit click-through in 1 click!
                    win.ignoresMouseEvents = NO;
                    win.level = NSScreenSaverWindowLevel + 1;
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
    [[NSColor clearColor] set];
    NSRectFill(self.bounds);

    NSRect r = NSInsetRect(self.bounds, 1.5, 1.5);
    if (r.size.width < 8 || r.size.height < 8) return;

    // Subtle dark outer halo for crisp legibility on any background
    NSBezierPath *halo = [NSBezierPath bezierPathWithRoundedRect:r xRadius:2.5 yRadius:2.5];
    halo.lineWidth = 3.2;
    [[NSColor colorWithCalibratedWhite:0.0 alpha:0.38] setStroke];
    [halo stroke];

    NSColor *borderCol = self.paused
        ? [NSColor colorWithCalibratedRed:0.96 green:0.62 blue:0.04 alpha:0.92]
        : [NSColor colorWithCalibratedRed:0.92 green:0.25 blue:0.20 alpha:0.90];
    NSColor *cornerCol = self.paused
        ? [NSColor colorWithCalibratedRed:0.99 green:0.75 blue:0.14 alpha:1.0]
        : [NSColor colorWithCalibratedRed:1.0 green:0.27 blue:0.23 alpha:1.0];

    NSBezierPath *outline = [NSBezierPath bezierPathWithRoundedRect:r xRadius:2.5 yRadius:2.5];
    outline.lineWidth = 1.8;
    [borderCol setStroke];
    [outline stroke];

    CGFloat arm = MIN(18.0, MIN(r.size.width * 0.25, r.size.height * 0.25));
    CGFloat minX = NSMinX(r), maxX = NSMaxX(r), minY = NSMinY(r), maxY = NSMaxY(r);
    NSBezierPath *corners = [NSBezierPath bezierPath];
    corners.lineWidth = 3.0;
    corners.lineCapStyle = NSLineCapStyleRound;
    // Bottom-left
    [corners moveToPoint:NSMakePoint(minX, minY + arm)];
    [corners lineToPoint:NSMakePoint(minX, minY)];
    [corners lineToPoint:NSMakePoint(minX + arm, minY)];
    // Bottom-right
    [corners moveToPoint:NSMakePoint(maxX - arm, minY)];
    [corners lineToPoint:NSMakePoint(maxX, minY)];
    [corners lineToPoint:NSMakePoint(maxX, minY + arm)];
    // Top-left
    [corners moveToPoint:NSMakePoint(minX, maxY - arm)];
    [corners lineToPoint:NSMakePoint(minX, maxY)];
    [corners lineToPoint:NSMakePoint(minX + arm, maxY)];
    // Top-right
    [corners moveToPoint:NSMakePoint(maxX - arm, maxY)];
    [corners lineToPoint:NSMakePoint(maxX, maxY)];
    [corners lineToPoint:NSMakePoint(maxX, maxY - arm)];
    [cornerCol setStroke];
    [corners stroke];
}
@end

@interface NullShotRecordHudController : NSObject
@property (nonatomic, strong) NullShotNonActivatingPanel *framePanel;
@property (nonatomic, strong) NullShotRecordFrameView *frameView;
@property (nonatomic, strong) NullShotNonActivatingPanel *hudPanel;
@property (nonatomic, strong) NSView *dotView;
@property (nonatomic, strong) NSTextField *timeLabel;
@property (nonatomic, strong) NSTextField *metaLabel;
@property (nonatomic, strong) NullShotHudButton *pauseBtn;
@property (nonatomic, strong) NullShotHudButton *stopBtn;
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

static BOOL gNullShotIsEnglish = NO;
#define NS_T(zh, en) (gNullShotIsEnglish ? (en) : (zh))

void ns_set_ui_language(bool is_english) {
    gNullShotIsEnglish = is_english ? YES : NO;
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
        // Tear down any previous panels cleanly first
        if (gRecHudCtrl) {
            [gRecHudCtrl.keepAliveTimer invalidate];
            [gRecHudCtrl.hudPanel orderOut:nil];
            [gRecHudCtrl.framePanel orderOut:nil];
            gRecHudCtrl = nil;
        }

        CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
        CGFloat primaryW = CGDisplayBounds(CGMainDisplayID()).size.width;
        if (primaryH < 100.0) primaryH = 1080.0;
        if (primaryW < 100.0) primaryW = 1440.0;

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
            [suffix appendFormat:@" · 🛡%u", live_redaction_count];
        }
        if (has_watermark) {
            [suffix appendString:NS_T(@" · 水印", @" · WM")];
        }
        ctrl.badgeSuffix = suffix;

        // 1. Click-through red recording viewfinder frame hugging OUTSIDE the recorded region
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

        // 2. Fixed-size non-activating frosted recording control pill (364 x 44, draggable, NEVER resizable, NEVER hides!)
        CGFloat hudW = 364.0;
        CGFloat hudH = 44.0;
        CGFloat hudX = MAX(16.0, MIN((CGFloat)global_x, primaryW - hudW - 16.0));
        CGFloat hudTopY;
        if (global_y >= 102.0) {
            hudTopY = (CGFloat)global_y - hudH - 10.0;
        } else if ((CGFloat)global_y + (CGFloat)logical_h + hudH + 14.0 <= primaryH) {
            hudTopY = (CGFloat)global_y + (CGFloat)logical_h + 10.0;
        } else {
            hudTopY = primaryH - hudH - 28.0;
        }
        CGFloat hudAppKitY = primaryH - (hudTopY + hudH);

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

        NSVisualEffectView *bg = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, hudW, hudH)];
        bg.material = NSVisualEffectMaterialHUDWindow;
        bg.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        bg.state = NSVisualEffectStateActive;
        bg.appearance = [NSAppearance appearanceNamed:NSAppearanceNameVibrantDark];
        bg.wantsLayer = YES;
        bg.layer.cornerRadius = 13.0;
        bg.layer.masksToBounds = YES;
        bg.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.10 green:0.11 blue:0.14 alpha:0.86].CGColor;
        bg.layer.borderWidth = 1.0;
        bg.layer.borderColor = [NSColor colorWithCalibratedRed:0.92 green:0.25 blue:0.20 alpha:0.55].CGColor;

        // Pulsing red recording dot
        NSView *dot = [[NSView alloc] initWithFrame:NSMakeRect(14, 17, 10, 10)];
        dot.wantsLayer = YES;
        dot.layer.cornerRadius = 5.0;
        dot.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.96 green:0.26 blue:0.21 alpha:1.0].CGColor;
        [bg addSubview:dot];
        ctrl.dotView = dot;

        // Monospace timer
        NSTextField *timeLbl = [NSTextField labelWithString:@"00:00"];
        timeLbl.frame = NSMakeRect(30, 11, 56, 22);
        timeLbl.font = [NSFont monospacedDigitSystemFontOfSize:14.5 weight:NSFontWeightSemibold];
        timeLbl.textColor = [NSColor whiteColor];
        [bg addSubview:timeLbl];
        ctrl.timeLabel = timeLbl;

        // Format + frame count + badge suffix
        NSTextField *metaLbl = [NSTextField labelWithString:[NSString stringWithFormat:@"%@ · 0f%@", fmtStr, suffix]];
        metaLbl.frame = NSMakeRect(86, 13, 146, 18);
        metaLbl.font = [NSFont systemFontOfSize:11.5 weight:NSFontWeightRegular];
        metaLbl.textColor = [NSColor colorWithCalibratedWhite:0.78 alpha:1.0];
        metaLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        [bg addSubview:metaLbl];
        ctrl.metaLabel = metaLbl;

        // Pause / Resume button (single-click works even when another app is active!)
        NullShotHudButton *pauseBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(hudW - 126, 8, 54, 28)];
        pauseBtn.bordered = NO;
        pauseBtn.wantsLayer = YES;
        pauseBtn.layer.cornerRadius = 7.0;
        pauseBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.22 green:0.23 blue:0.27 alpha:1.0].CGColor;
        pauseBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"暂停", @"Pause")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        pauseBtn.target = ctrl;
        pauseBtn.action = @selector(onTogglePause:);
        [bg addSubview:pauseBtn];
        ctrl.pauseBtn = pauseBtn;

        // Stop button
        NullShotHudButton *stopBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(hudW - 66, 8, 54, 28)];
        stopBtn.bordered = NO;
        stopBtn.wantsLayer = YES;
        stopBtn.layer.cornerRadius = 7.0;
        stopBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.92 green:0.25 blue:0.20 alpha:1.0].CGColor;
        stopBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"停止", @"Stop")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightSemibold],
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
            ? [NSColor colorWithCalibratedRed:0.96 green:0.62 blue:0.04 alpha:1.0].CGColor
            : [NSColor colorWithCalibratedRed:0.96 green:0.26 blue:0.21 alpha:1.0].CGColor;
        gRecHudCtrl.pauseBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:(is_paused ? NS_T(@"继续", @"Resume") : NS_T(@"暂停", @"Pause"))
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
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

// ── Native Floating Recording Completion Card (Copy / Save As / Reveal in Finder / Delete) ──

@interface NullShotRecDoneController : NSObject
@property (nonatomic, strong) NullShotNonActivatingPanel *panel;
@property (nonatomic, copy) NSString *filePath;
@property (nonatomic, copy) NSString *formatLabel;
@property (nonatomic, strong) NullShotHudButton *btnCopy;
@property (nonatomic, strong) NSTextField *subLabel;
@property (nonatomic, strong) NSView *trimDrawer;
@property (nonatomic, strong) NSSlider *trimStartSlider;
@property (nonatomic, strong) NSSlider *trimEndSlider;
@property (nonatomic, strong) NSTextField *trimRangeLabel;
@property (nonatomic, strong) NSSegmentedControl *qualitySeg;
@property (nonatomic, strong) NullShotHudButton *btnApplyTrim;
@property (nonatomic, assign) double totalDurationSec;
@property (nonatomic, assign) BOOL isMp4;
@property (nonatomic, assign) BOOL trimExpanded;
@end

static NSString *ns_format_bytes(unsigned long long bytes) {
    if (bytes >= 1024ULL * 1024ULL) {
        return [NSString stringWithFormat:@"%.1f MB", (double)bytes / (1024.0 * 1024.0)];
    }
    return [NSString stringWithFormat:@"%.0f KB", MAX(1.0, (double)bytes / 1024.0)];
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

static double ns_gif_total_duration(NSString *path) {
    NSURL *url = [NSURL fileURLWithPath:path];
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
    if (!src) return 1.0;
    size_t cnt = CGImageSourceGetCount(src);
    double sum = 0.0;
    for (size_t i = 0; i < cnt; i++) {
        sum += ns_gif_frame_delay(src, i);
    }
    CFRelease(src);
    return MAX(0.5, sum);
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

    // mode: 0 = original trim, 1 = 720px balanced, 2 = 480px compact (stride 2)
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

- (void)dismissPanel {
    if (self.panel) {
        [self.panel orderOut:nil];
        self.panel = nil;
    }
    if (gRecDoneCtrl == self) {
        gRecDoneCtrl = nil;
    }
}

- (void)onClose:(id)sender {
    (void)sender;
    [self dismissPanel];
}

- (void)onToggleTrim:(id)sender {
    (void)sender;
    if (!self.panel || !self.trimDrawer) return;
    self.trimExpanded = !self.trimExpanded;
    NSRect f = self.panel.frame;
    CGFloat extraH = 104.0;
    if (self.trimExpanded) {
        f.size.height += extraH;
        self.trimDrawer.hidden = NO;
    } else {
        f.size.height -= extraH;
        self.trimDrawer.hidden = YES;
    }
    [self.panel setFrame:f display:YES animate:YES];
}

- (void)onTrimSliderChanged:(id)sender {
    (void)sender;
    if (!self.trimStartSlider || !self.trimEndSlider) return;
    double st = self.trimStartSlider.doubleValue;
    double en = self.trimEndSlider.doubleValue;
    if (st > en - 0.3) {
        if (sender == self.trimStartSlider) {
            st = MAX(0.0, en - 0.3);
            self.trimStartSlider.doubleValue = st;
        } else {
            en = MIN(self.totalDurationSec, st + 0.3);
            self.trimEndSlider.doubleValue = en;
        }
    }
    self.trimRangeLabel.stringValue = [NSString stringWithFormat:NS_T(@"保留 %.1fs – %.1fs（共 %.1fs）", @"Keep %.1fs – %.1fs (%.1fs)"), st, en, MAX(0.0, en - st)];
}

- (void)onApplyTrim:(id)sender {
    (void)sender;
    if (!self.filePath || self.totalDurationSec <= 0.3) return;
    double st = self.trimStartSlider.doubleValue;
    double en = self.trimEndSlider.doubleValue;
    if (en - st < 0.25) return;

    NSInteger qMode = self.qualitySeg ? self.qualitySeg.selectedSegment : 0;
    NSString *srcPath = [self.filePath copy];
    unsigned long long oldBytes = [[[NSFileManager defaultManager] attributesOfItemAtPath:srcPath error:nil] fileSize];

    self.btnApplyTrim.enabled = NO;
    self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
        initWithString:NS_T(@"处理中…", @"Working…")
            attributes:@{
                NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                NSForegroundColorAttributeName: [NSColor whiteColor],
            }];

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
                    self.totalDurationSec = newDur;
                    self.trimStartSlider.maxValue = newDur;
                    self.trimStartSlider.doubleValue = 0.0;
                    self.trimEndSlider.maxValue = newDur;
                    self.trimEndSlider.doubleValue = newDur;
                    self.trimRangeLabel.stringValue = [NSString stringWithFormat:NS_T(@"完成 · %@ → %@ ✓", @"Done · %@ → %@ ✓"), ns_format_bytes(oldBytes), ns_format_bytes(newBytes)];
                    uint64_t secs = (uint64_t)llround(newDur);
                    self.subLabel.stringValue = [NSString stringWithFormat:NS_T(@"%02llu:%02llu · %@ · 已优化保存", @"%02llu:%02llu · %@ · Optimized"), secs / 60, secs % 60, ns_format_bytes(newBytes)];
                } else {
                    [fm removeItemAtPath:tmpPath error:nil];
                    self.trimRangeLabel.stringValue = NS_T(@"GIF 处理失败", @"GIF processing failed");
                }
                self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
                    initWithString:NS_T(@"应用处理", @"Apply")
                        attributes:@{
                            NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                            NSForegroundColorAttributeName: [NSColor whiteColor],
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
                double newDur = MAX(0.25, en - st);
                self.totalDurationSec = newDur;
                self.trimStartSlider.maxValue = newDur;
                self.trimStartSlider.doubleValue = 0.0;
                self.trimEndSlider.maxValue = newDur;
                self.trimEndSlider.doubleValue = newDur;
                unsigned long long newBytes = [[fm attributesOfItemAtPath:srcPath error:nil] fileSize];
                self.trimRangeLabel.stringValue = [NSString stringWithFormat:NS_T(@"完成 · %@ → %@ ✓", @"Done · %@ → %@ ✓"), ns_format_bytes(oldBytes), ns_format_bytes(newBytes)];
                uint64_t secs = (uint64_t)llround(newDur);
                self.subLabel.stringValue = [NSString stringWithFormat:NS_T(@"%02llu:%02llu · %@ · 已优化保存", @"%02llu:%02llu · %@ · Optimized"), secs / 60, secs % 60, ns_format_bytes(newBytes)];
                self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
                    initWithString:NS_T(@"应用处理", @"Apply")
                        attributes:@{
                            NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                            NSForegroundColorAttributeName: [NSColor whiteColor],
                        }];
            } else {
                [[NSFileManager defaultManager] removeItemAtPath:tmpPath error:nil];
                self.trimRangeLabel.stringValue = NS_T(@"处理失败（视频过短或格式受限）", @"Processing failed (clip too short or unsupported)");
                self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
                    initWithString:NS_T(@"重试", @"Retry")
                        attributes:@{
                            NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                            NSForegroundColorAttributeName: [NSColor whiteColor],
                        }];
            }
        });
    }];
}

- (void)onCopy:(id)sender {
    (void)sender;
    if (!self.filePath) return;
    if (ns_copy_file_to_clipboard([self.filePath UTF8String])) {
        self.btnCopy.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.10 green:0.72 blue:0.42 alpha:1.0].CGColor;
        self.btnCopy.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"已复制 ✓", @"Copied ✓")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightSemibold],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.0 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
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

    // Hide floating card while native Save dialog is presented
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
    if (self.filePath) {
        [[NSFileManager defaultManager] removeItemAtPath:self.filePath error:nil];
    }
    [self dismissPanel];
}

@end

static NSImage *generate_recording_thumbnail(NSString *path, NSString *fmt) {
    if (!path) return nil;
    if ([[fmt uppercaseString] isEqualToString:@"GIF"]) {
        return [[NSImage alloc] initWithContentsOfFile:path];
    }
    NSURL *url = [NSURL fileURLWithPath:path];
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
    AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
    gen.appliesPreferredTrackTransform = YES;
    gen.maximumSize = CGSizeMake(240, 200);
    NSError *err = nil;
    CGImageRef cgImg = [gen copyCGImageAtTime:CMTimeMake(0, 1) actualTime:NULL error:&err];
    if (!cgImg) return nil;
    NSImage *img = [[NSImage alloc] initWithCGImage:cgImg size:NSZeroSize];
    CGImageRelease(cgImg);
    return img;
}

void ns_show_recording_done_panel(const char *file_path, const char *format_label, uint64_t elapsed_ms) {
    if (!file_path) return;
    NSString *pathStr = [NSString stringWithUTF8String:file_path];
    NSString *fmtStr = format_label ? [NSString stringWithUTF8String:format_label] : @"MP4";

    dispatch_async(dispatch_get_main_queue(), ^{
        if (gRecDoneCtrl) {
            [gRecDoneCtrl dismissPanel];
        }

        NSDictionary *attrs = [[NSFileManager defaultManager] attributesOfItemAtPath:pathStr error:nil];
        unsigned long long bytes = [attrs fileSize];
        NSString *sizeStr = (bytes >= 1024 * 1024)
            ? [NSString stringWithFormat:@"%.1f MB", (double)bytes / (1024.0 * 1024.0)]
            : [NSString stringWithFormat:@"%.0f KB", MAX(1.0, (double)bytes / 1024.0)];
        uint64_t secs = elapsed_ms / 1000;
        NSString *durStr = [NSString stringWithFormat:@"%02llu:%02llu", secs / 60, secs % 60];

        NSScreen *scr = [NSScreen mainScreen] ?: [NSScreen screens].firstObject;
        NSRect vf = scr ? scr.visibleFrame : NSMakeRect(0, 0, 1440, 900);
        BOOL isMp4 = [[fmtStr uppercaseString] isEqualToString:@"MP4"];
        double totalSec = MAX(0.5, (double)elapsed_ms / 1000.0);
        if (isMp4) {
            AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:pathStr] options:nil];
            double ad = CMTimeGetSeconds(asset.duration);
            if (isfinite(ad) && ad > 0.2) totalSec = ad;
        } else {
            double gd = ns_gif_total_duration(pathStr);
            if (isfinite(gd) && gd > 0.2) totalSec = gd;
        }
        CGFloat cardW = 456.0;
        CGFloat cardH = 108.0;
        CGFloat px = NSMaxX(vf) - cardW - 22.0;
        CGFloat py = NSMinY(vf) + 22.0;

        NullShotRecDoneController *ctrl = [[NullShotRecDoneController alloc] init];
        ctrl.filePath = pathStr;
        ctrl.formatLabel = fmtStr;
        ctrl.isMp4 = isMp4;
        ctrl.totalDurationSec = totalSec;

        NullShotNonActivatingPanel *panel = [[NullShotNonActivatingPanel alloc]
            initWithContentRect:NSMakeRect(px, py, cardW, cardH)
                      styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        panel.opaque = NO;
        panel.backgroundColor = [NSColor clearColor];
        panel.hasShadow = YES;
        panel.floatingPanel = YES;
        panel.becomesKeyOnlyIfNeeded = YES;
        panel.hidesOnDeactivate = NO;
        panel.canHide = NO;
        panel.movableByWindowBackground = YES;
        panel.level = (NSWindowLevel)CGShieldingWindowLevel();
        panel.collectionBehavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary |
            NSWindowCollectionBehaviorStationary |
            NSWindowCollectionBehaviorIgnoresCycle;

        NSVisualEffectView *bg = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, cardW, cardH)];
        bg.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        bg.material = NSVisualEffectMaterialHUDWindow;
        bg.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        bg.state = NSVisualEffectStateActive;
        bg.appearance = [NSAppearance appearanceNamed:NSAppearanceNameVibrantDark];
        bg.wantsLayer = YES;
        bg.layer.cornerRadius = 14.0;
        bg.layer.masksToBounds = YES;
        bg.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.10 green:0.11 blue:0.14 alpha:0.90].CGColor;
        bg.layer.borderWidth = 1.0;
        bg.layer.borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.14].CGColor;

        // Top fixed 108pt header container (stays anchored at top when trim drawer expands!)
        NSView *headerBox = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, cardW, cardH)];
        headerBox.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
        [bg addSubview:headerBox];

        // Left thumbnail preview
        NSImageView *thumbView = [[NSImageView alloc] initWithFrame:NSMakeRect(12, 14, 96, 80)];
        thumbView.wantsLayer = YES;
        thumbView.layer.cornerRadius = 8.0;
        thumbView.layer.masksToBounds = YES;
        thumbView.layer.backgroundColor = [NSColor colorWithCalibratedWhite:0.06 alpha:1.0].CGColor;
        thumbView.layer.borderWidth = 0.8;
        thumbView.layer.borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.12].CGColor;
        thumbView.imageScaling = NSImageScaleProportionallyUpOrDown;
        NSImage *thumb = generate_recording_thumbnail(pathStr, fmtStr);
        if (thumb) {
            thumbView.image = thumb;
        }
        [headerBox addSubview:thumbView];

        // Title & metadata
        NSTextField *titleLbl = [NSTextField labelWithString:[NSString stringWithFormat:NS_T(@"%@ 录制完成", @"%@ Recording Saved"), fmtStr]];
        titleLbl.frame = NSMakeRect(120, 72, 210, 20);
        titleLbl.font = [NSFont systemFontOfSize:13.5 weight:NSFontWeightSemibold];
        titleLbl.textColor = [NSColor whiteColor];
        [headerBox addSubview:titleLbl];

        NSTextField *subLbl = [NSTextField labelWithString:[NSString stringWithFormat:NS_T(@"%@ · %@ · 已存至保存目录", @"%@ · %@ · Saved"), durStr, sizeStr]];
        subLbl.frame = NSMakeRect(120, 52, cardW - 140, 16);
        subLbl.font = [NSFont systemFontOfSize:11.0 weight:NSFontWeightRegular];
        subLbl.textColor = [NSColor colorWithCalibratedWhite:0.74 alpha:1.0];
        [headerBox addSubview:subLbl];
        ctrl.subLabel = subLbl;

        // Close button (top-right)
        NullShotHudButton *closeBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(cardW - 30, cardH - 28, 20, 20)];
        closeBtn.bordered = NO;
        closeBtn.wantsLayer = YES;
        closeBtn.layer.cornerRadius = 10.0;
        closeBtn.layer.backgroundColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.10].CGColor;
        closeBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:@"×"
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:13.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor colorWithCalibratedWhite:0.85 alpha:1.0],
                }];
        closeBtn.target = ctrl;
        closeBtn.action = @selector(onClose:);
        [headerBox addSubview:closeBtn];

        // Bottom action buttons: [复制] [另存为] [裁剪(MP4)] [访达] [删]
        CGFloat bx = 120.0;
        NullShotHudButton *copyBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(bx, 14, 68, 28)];
        bx += 74.0;
        copyBtn.bordered = NO;
        copyBtn.wantsLayer = YES;
        copyBtn.layer.cornerRadius = 7.0;
        copyBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.06 green:0.44 blue:0.96 alpha:1.0].CGColor;
        copyBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"复制", @"Copy")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightSemibold],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        copyBtn.target = ctrl;
        copyBtn.action = @selector(onCopy:);
        [headerBox addSubview:copyBtn];
        ctrl.btnCopy = copyBtn;

        NullShotHudButton *saveBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(bx, 14, 58, 28)];
        bx += 64.0;
        saveBtn.bordered = NO;
        saveBtn.wantsLayer = YES;
        saveBtn.layer.cornerRadius = 7.0;
        saveBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.22 green:0.23 blue:0.27 alpha:1.0].CGColor;
        saveBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"另存为", @"Save As")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        saveBtn.target = ctrl;
        saveBtn.action = @selector(onSaveAs:);
        [headerBox addSubview:saveBtn];

        NullShotHudButton *trimBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(bx, 14, 72, 28)];
        bx += 78.0;
        trimBtn.bordered = NO;
        trimBtn.wantsLayer = YES;
        trimBtn.layer.cornerRadius = 7.0;
        trimBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.22 green:0.23 blue:0.27 alpha:1.0].CGColor;
        trimBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"裁剪/压缩", @"Trim / Opt")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        trimBtn.target = ctrl;
        trimBtn.action = @selector(onToggleTrim:);
        [headerBox addSubview:trimBtn];

        NullShotHudButton *finderBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(bx, 14, 48, 28)];
        bx += 54.0;
        finderBtn.bordered = NO;
        finderBtn.wantsLayer = YES;
        finderBtn.layer.cornerRadius = 7.0;
        finderBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.22 green:0.23 blue:0.27 alpha:1.0].CGColor;
        finderBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"访达", @"Finder")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        finderBtn.target = ctrl;
        finderBtn.action = @selector(onReveal:);
        [headerBox addSubview:finderBtn];

        NullShotHudButton *delBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(bx, 14, 36, 28)];
        delBtn.bordered = NO;
        delBtn.wantsLayer = YES;
        delBtn.layer.cornerRadius = 7.0;
        delBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.42 green:0.16 blue:0.16 alpha:0.90].CGColor;
        delBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"删", @"Del")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor colorWithCalibratedRed:1.0 green:0.65 blue:0.65 alpha:1.0],
                }];
        delBtn.target = ctrl;
        delBtn.action = @selector(onDelete:);
        [headerBox addSubview:delBtn];

        // Expandable Trim + Compression drawer at bottom (supports BOTH MP4 & GIF!)
        {
            NSView *drawer = [[NSView alloc] initWithFrame:NSMakeRect(12, 8, cardW - 24, 96)];
            drawer.autoresizingMask = NSViewWidthSizable | NSViewMaxYMargin;
            drawer.hidden = YES;

            NSArray<NSString *> *qLabels = isMp4
                ? @[NS_T(@"原画无损", @"Lossless"), NS_T(@"高清 720p", @"720p"), NS_T(@"轻量分享", @"Compact")]
                : @[NS_T(@"原画裁剪", @"Original"), NS_T(@"标准 720px", @"720px"), NS_T(@"轻量 480px", @"480px Lite")];
            NSSegmentedControl *qSeg = [NSSegmentedControl segmentedControlWithLabels:qLabels
                                                                       trackingMode:NSSegmentSwitchTrackingSelectOne
                                                                             target:nil
                                                                             action:nil];
            qSeg.frame = NSMakeRect(0, 70, cardW - 114, 22);
            qSeg.selectedSegment = 0;
            qSeg.controlSize = NSControlSizeSmall;
            [drawer addSubview:qSeg];
            ctrl.qualitySeg = qSeg;

            NullShotHudButton *applyBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(cardW - 102, 70, 78, 22)];
            applyBtn.bordered = NO;
            applyBtn.wantsLayer = YES;
            applyBtn.layer.cornerRadius = 6.0;
            applyBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.12 green:0.68 blue:0.42 alpha:1.0].CGColor;
            applyBtn.attributedTitle = [[NSAttributedString alloc]
                initWithString:NS_T(@"应用处理", @"Apply")
                    attributes:@{
                        NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                        NSForegroundColorAttributeName: [NSColor whiteColor],
                    }];
            applyBtn.target = ctrl;
            applyBtn.action = @selector(onApplyTrim:);
            [drawer addSubview:applyBtn];
            ctrl.btnApplyTrim = applyBtn;

            NSTextField *rangeLbl = [NSTextField labelWithString:[NSString stringWithFormat:NS_T(@"保留 0.0s – %.1fs（支持掐头去尾与一键瘦身）", @"Keep 0.0s – %.1fs (Trim & Compress)"), totalSec]];
            rangeLbl.frame = NSMakeRect(0, 46, cardW - 28, 16);
            rangeLbl.font = [NSFont monospacedDigitSystemFontOfSize:10.5 weight:NSFontWeightMedium];
            rangeLbl.textColor = [NSColor colorWithCalibratedWhite:0.82 alpha:1.0];
            [drawer addSubview:rangeLbl];
            ctrl.trimRangeLabel = rangeLbl;

            NSTextField *sLbl = [NSTextField labelWithString:NS_T(@"起", @"In")];
            sLbl.frame = NSMakeRect(0, 24, 18, 16);
            sLbl.font = [NSFont systemFontOfSize:10.5];
            sLbl.textColor = [NSColor colorWithCalibratedWhite:0.65 alpha:1.0];
            [drawer addSubview:sLbl];

            NSSlider *sSl = [NSSlider sliderWithValue:0.0 minValue:0.0 maxValue:totalSec target:ctrl action:@selector(onTrimSliderChanged:)];
            sSl.frame = NSMakeRect(20, 22, cardW - 48, 18);
            sSl.continuous = YES;
            [drawer addSubview:sSl];
            ctrl.trimStartSlider = sSl;

            NSTextField *eLbl = [NSTextField labelWithString:NS_T(@"止", @"Out")];
            eLbl.frame = NSMakeRect(0, 2, 18, 16);
            eLbl.font = [NSFont systemFontOfSize:10.5];
            eLbl.textColor = [NSColor colorWithCalibratedWhite:0.65 alpha:1.0];
            [drawer addSubview:eLbl];

            NSSlider *eSl = [NSSlider sliderWithValue:totalSec minValue:0.0 maxValue:totalSec target:ctrl action:@selector(onTrimSliderChanged:)];
            eSl.frame = NSMakeRect(20, 0, cardW - 48, 18);
            eSl.continuous = YES;
            [drawer addSubview:eSl];
            ctrl.trimEndSlider = eSl;

            [bg addSubview:drawer];
            ctrl.trimDrawer = drawer;
        }

        panel.contentView = bg;
        ctrl.panel = panel;
        gRecDoneCtrl = ctrl;
        [panel orderFrontRegardless];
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

        BOOL isDark = [[NSApp effectiveAppearance] bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] == NSAppearanceNameDarkAqua;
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
        BOOL isDark = [[NSApp effectiveAppearance] bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] == NSAppearanceNameDarkAqua;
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

            NSVisualEffectView *bg = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, pw, ph)];
            bg.material = NSVisualEffectMaterialHUDWindow;
            bg.blendingMode = NSVisualEffectBlendingModeBehindWindow;
            bg.state = NSVisualEffectStateActive;
            bg.appearance = [NSAppearance appearanceNamed:NSAppearanceNameVibrantDark];
            bg.wantsLayer = YES;
            bg.layer.cornerRadius = 22.0;
            bg.layer.masksToBounds = YES;
            bg.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.08 green:0.09 blue:0.12 alpha:0.88].CGColor;
            bg.layer.borderWidth = 1.2;
            bg.layer.borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.18].CGColor;

            NSTextField *numLbl = [NSTextField labelWithString:@"3"];
            numLbl.frame = NSMakeRect(0, 34, pw, 68);
            numLbl.alignment = NSTextAlignmentCenter;
            numLbl.font = [NSFont monospacedDigitSystemFontOfSize:58.0 weight:NSFontWeightBold];
            numLbl.textColor = [NSColor whiteColor];
            [bg addSubview:numLbl];

            NSTextField *capLbl = [NSTextField labelWithString:cap];
            capLbl.frame = NSMakeRect(6, 12, pw - 12, 18);
            capLbl.alignment = NSTextAlignmentCenter;
            capLbl.font = [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium];
            capLbl.textColor = [NSColor colorWithCalibratedWhite:0.78 alpha:1.0];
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
