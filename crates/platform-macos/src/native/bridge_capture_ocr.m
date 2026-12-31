#import "bridge_internal.h"

char *ns_dup_nsstring(NSString *str) {
    if (!str) return NULL;
    const char *utf8 = [str UTF8String];
    if (!utf8) return NULL;
    return strdup(utf8);
}

char *ns_json_from_object(id obj) {
    if (!obj) return strdup("[]");
    NSError *err = nil;
    NSData *data = [NSJSONSerialization dataWithJSONObject:obj options:0 error:&err];
    if (!data || err) return strdup("[]");
    NSString *str = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    return ns_dup_nsstring(str);
}

void ns_free_string(char *ptr) {
    if (ptr) free(ptr);
}

void ns_free_image_buffer(NsImageBuffer buf) {
    if (buf.data) free(buf.data);
    if (buf.error) free(buf.error);
}

bool ns_check_screen_permission(void) {
    return CGPreflightScreenCaptureAccess();
}

bool ns_check_accessibility_permission(void) {
    return AXIsProcessTrusted() ? true : false;
}

void ns_request_accessibility_permission(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NSDictionary *opts = @{(__bridge id)kAXTrustedCheckOptionPrompt: @YES};
        AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)opts);
    });
}

bool ns_check_mic_permission(void) {
    return [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio] == AVAuthorizationStatusAuthorized;
}

bool ns_check_camera_permission(void) {
    return [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo] == AVAuthorizationStatusAuthorized;
}

uint32_t ns_cursor_display_id(void) {
    @autoreleasepool {
        NSPoint loc = [NSEvent mouseLocation];
        for (NSScreen *scr in [NSScreen screens]) {
            if (NSPointInRect(loc, scr.frame)) {
                NSNumber *num = scr.deviceDescription[@"NSScreenNumber"];
                if (num) return [num unsignedIntValue];
            }
        }
        return (uint32_t)CGMainDisplayID();
    }
}

NsImageBuffer ns_read_image_from_clipboard(void) {
    @autoreleasepool {
        NsImageBuffer out = {0};
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        NSImage *img = [[NSImage alloc] initWithPasteboard:pb];
        if (!img) {
            NSData *png = [pb dataForType:NSPasteboardTypePNG];
            if (png) img = [[NSImage alloc] initWithData:png];
        }
        if (!img) {
            NSData *tiff = [pb dataForType:NSPasteboardTypeTIFF];
            if (tiff) img = [[NSImage alloc] initWithData:tiff];
        }
        if (!img) {
            out.error = strdup("Clipboard does not contain an image");
            return out;
        }
        CGImageRef cg = [img CGImageForProposedRect:NULL context:nil hints:nil];
        if (!cg) {
            out.error = strdup("Could not decode clipboard image");
            return out;
        }
        size_t w = CGImageGetWidth(cg);
        size_t h = CGImageGetHeight(cg);
        if (w == 0 || h == 0) {
            out.error = strdup("Empty clipboard image");
            return out;
        }
        size_t stride = w * 4;
        size_t len = stride * h;
        uint8_t *buf = (uint8_t *)calloc(len, 1);
        if (!buf) {
            out.error = strdup("Out of memory reading clipboard image");
            return out;
        }
        CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
        CGContextRef ctx = CGBitmapContextCreate(
            buf, w, h, 8, stride, cs,
            kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big
        );
        CGColorSpaceRelease(cs);
        if (!ctx) {
            free(buf);
            out.error = strdup("Failed to create bitmap context");
            return out;
        }
        CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), cg);
        CGContextRelease(ctx);
        // Unpremultiply alpha cleanly
        for (size_t i = 0; i < len; i += 4) {
            uint8_t a = buf[i + 3];
            if (a > 0 && a < 255) {
                buf[i]     = (uint8_t)MIN(255u, ((uint32_t)buf[i] * 255u) / a);
                buf[i + 1] = (uint8_t)MIN(255u, ((uint32_t)buf[i + 1] * 255u) / a);
                buf[i + 2] = (uint8_t)MIN(255u, ((uint32_t)buf[i + 2] * 255u) / a);
            }
        }
        out.data = buf;
        out.len = len;
        out.width = (uint32_t)w;
        out.height = (uint32_t)h;
        NSScreen *mainScr = [NSScreen mainScreen];
        out.scale_factor = mainScr ? (float)mainScr.backingScaleFactor : 2.0f;
        return out;
    }
}

static NSString *ns_launch_agent_plist_path(void) {
    return [[NSHomeDirectory() stringByAppendingPathComponent:@"Library/LaunchAgents"]
        stringByAppendingPathComponent:@"com.nullshot.app.plist"];
}

bool ns_is_launch_at_login(void) {
    @autoreleasepool {
        if (@available(macOS 13.0, *)) {
            if ([SMAppService mainAppService].status == SMAppServiceStatusEnabled) {
                return true;
            }
        }
        return [[NSFileManager defaultManager] fileExistsAtPath:ns_launch_agent_plist_path()] ? true : false;
    }
}

bool ns_set_launch_at_login(bool enabled) {
    @autoreleasepool {
        if (@available(macOS 13.0, *)) {
            NSError *err = nil;
            BOOL ok = enabled
                ? [[SMAppService mainAppService] registerAndReturnError:&err]
                : [[SMAppService mainAppService] unregisterAndReturnError:&err];
            if (ok) {
                if (!enabled) {
                    [[NSFileManager defaultManager] removeItemAtPath:ns_launch_agent_plist_path() error:nil];
                }
                return true;
            }
        }
        // Clean LaunchAgent fallback for local/unsigned dev bundles
        NSString *plistPath = ns_launch_agent_plist_path();
        NSFileManager *fm = [NSFileManager defaultManager];
        if (!enabled) {
            [fm removeItemAtPath:plistPath error:nil];
            return true;
        }
        NSString *execPath = [[NSBundle mainBundle] executablePath];
        if (!execPath || execPath.length == 0) return false;
        [fm createDirectoryAtPath:[plistPath stringByDeletingLastPathComponent]
      withIntermediateDirectories:YES
                       attributes:nil
                            error:nil];
        NSDictionary *plist = @{
            @"Label": @"com.nullshot.app",
            @"ProgramArguments": @[execPath],
            @"RunAtLoad": @YES,
            @"KeepAlive": @NO,
        };
        return [plist writeToFile:plistPath atomically:YES] ? true : false;
    }
}

bool ns_activate_existing_instance(void) {
    @autoreleasepool {
        NSString *bid = [[NSBundle mainBundle] bundleIdentifier] ?: @"com.nullshot.app";
        pid_t myPid = getpid();
        NSArray<NSRunningApplication *> *apps =
            [NSRunningApplication runningApplicationsWithBundleIdentifier:bid];
        for (NSRunningApplication *app in apps) {
            if (app.processIdentifier != myPid && !app.terminated) {
                [app activateWithOptions:NSApplicationActivateIgnoringOtherApps];
                return true;
            }
        }
        return false;
    }
}

static NSMutableDictionary<NSString *, NSValue *> *gClickThroughPinBars = nil;
static id gClickThroughGlobalMonitor = nil;
static id gClickThroughLocalMonitor = nil;

static NSRect ns_bar_screen_rect_for_window(NSWindow *win, NSRect barLocal) {
    NSRect contentScreen = [win contentRectForFrameRect:win.frame];
    return NSMakeRect(
        contentScreen.origin.x + barLocal.origin.x,
        contentScreen.origin.y + contentScreen.size.height - barLocal.origin.y - barLocal.size.height,
        barLocal.size.width,
        barLocal.size.height
    );
}

static void ns_update_click_through_windows_for_mouse(void) {
    if (!gClickThroughPinBars || gClickThroughPinBars.count == 0) {
        return;
    }
    // Never flip ignoresMouseEvents mid-click or mid-drag (in either direction) so
    // underlying app drags aren't hijacked and toolbar clicks never drop mouseUp.
    BOOL buttonDown = ([NSEvent pressedMouseButtons] != 0);
    if (buttonDown) {
        return;
    }
    NSPoint mouse = [NSEvent mouseLocation];
    for (NSWindow *win in [NSApp windows]) {
        if (!win.isVisible || !win.title) continue;
        NSValue *val = gClickThroughPinBars[win.title];
        if (!val) continue;
        NSRect barLocal = [val rectValue];
        if (barLocal.size.width <= 0.0 || barLocal.size.height <= 0.0) {
            if (!win.ignoresMouseEvents) {
                win.ignoresMouseEvents = YES;
            }
            continue;
        }
        NSRect barScreen = ns_bar_screen_rect_for_window(win, barLocal);
        NSRect hitRect = NSInsetRect(barScreen, -3.0, -3.0);
        BOOL inBar = NSPointInRect(mouse, hitRect);
        BOOL wantIgnore = !inBar;
        if (win.ignoresMouseEvents != wantIgnore) {
            win.ignoresMouseEvents = wantIgnore;
        }
    }
}

static void ns_sync_click_through_monitors(void) {
    BOOL needMonitors = (gClickThroughPinBars && gClickThroughPinBars.count > 0);
    if (needMonitors) {
        NSEventMask mask = NSEventMaskMouseMoved | NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp;
        if (!gClickThroughGlobalMonitor) {
            gClickThroughGlobalMonitor =
                [NSEvent addGlobalMonitorForEventsMatchingMask:mask
                                                       handler:^(__unused NSEvent *ev) {
                                                           ns_update_click_through_windows_for_mouse();
                                                       }];
        }
        if (!gClickThroughLocalMonitor) {
            gClickThroughLocalMonitor =
                [NSEvent addLocalMonitorForEventsMatchingMask:mask
                                                      handler:^NSEvent *(NSEvent *ev) {
                                                          ns_update_click_through_windows_for_mouse();
                                                          return ev;
                                                      }];
        }
    } else {
        if (gClickThroughGlobalMonitor) {
            [NSEvent removeMonitor:gClickThroughGlobalMonitor];
            gClickThroughGlobalMonitor = nil;
        }
        if (gClickThroughLocalMonitor) {
            [NSEvent removeMonitor:gClickThroughLocalMonitor];
            gClickThroughLocalMonitor = nil;
        }
    }
}

void ns_set_pin_window_click_through_rect(
    const char *title,
    bool click_through,
    float bar_x,
    float bar_y,
    float bar_w,
    float bar_h
) {
    if (!title) return;
    NSString *target = [NSString stringWithUTF8String:title];
    void (^apply)(void) = ^{
        if (!gClickThroughPinBars) {
            gClickThroughPinBars = [[NSMutableDictionary alloc] init];
        }
        if (click_through) {
            NSRect barLocal = NSMakeRect(bar_x, bar_y, bar_w, bar_h);
            gClickThroughPinBars[target] = [NSValue valueWithRect:barLocal];
            ns_sync_click_through_monitors();
            ns_update_click_through_windows_for_mouse();
        } else {
            [gClickThroughPinBars removeObjectForKey:target];
            ns_sync_click_through_monitors();
            for (NSWindow *win in [NSApp windows]) {
                if ([win.title isEqualToString:target]) {
                    win.ignoresMouseEvents = NO;
                }
            }
        }
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

void ns_set_pin_window_click_through(const char *title, bool click_through) {
    ns_set_pin_window_click_through_rect(title, click_through, 0.0f, 0.0f, 0.0f, 0.0f);
}

uint8_t ns_pin_window_pointer_state(const char *title) {
    if (!title || ![NSThread isMainThread]) return 0;
    ns_update_click_through_windows_for_mouse();
    NSString *target = [NSString stringWithUTF8String:title];
    NSPoint mouse = [NSEvent mouseLocation];
    for (NSWindow *win in [NSApp windows]) {
        if (!win.isVisible || ![win.title isEqualToString:target]) continue;
        NSRect contentScreen = [win contentRectForFrameRect:win.frame];
        if (!NSPointInRect(mouse, contentScreen)) {
            return 0;
        }
        NSValue *val = gClickThroughPinBars ? gClickThroughPinBars[target] : nil;
        if (val) {
            NSRect barLocal = [val rectValue];
            if (barLocal.size.width > 0.0 && barLocal.size.height > 0.0) {
                NSRect barScreen = ns_bar_screen_rect_for_window(win, barLocal);
                NSRect hitRect = NSInsetRect(barScreen, -3.0, -3.0);
                if (NSPointInRect(mouse, hitRect) && !win.ignoresMouseEvents) {
                    return 2;
                }
            }
        }
        return 1;
    }
    return 0;
}

@interface NullShotFileDragSource : NSObject <NSDraggingSource>
@end

@implementation NullShotFileDragSource
- (NSDragOperation)draggingSession:(NSDraggingSession *)session
sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    (void)session;
    (void)context;
    return NSDragOperationCopy;
}
@end

static NullShotFileDragSource *gFileDragSource = nil;

bool ns_start_file_drag(const char *file_path) {
    if (!file_path) return false;
    NSString *pathStr = [NSString stringWithUTF8String:file_path];
    if (![[NSFileManager defaultManager] fileExistsAtPath:pathStr]) return false;

    void (^startDragBlock)(void) = ^{
        NSWindow *win = [NSApp keyWindow];
        if (!win) {
            for (NSWindow *w in [NSApp windows]) {
                if ((w.styleMask & NSWindowStyleMaskTitled) != 0 && w.isVisible) {
                    win = w;
                    break;
                }
            }
        }
        NSView *view = win.contentView;
        NSEvent *ev = [NSApp currentEvent];
        if (!view || !ev) return;

        if (!gFileDragSource) {
            gFileDragSource = [[NullShotFileDragSource alloc] init];
        }
        NSURL *fileURL = [NSURL fileURLWithPath:pathStr];
        NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:fileURL];

        NSImage *preview = [[NSImage alloc] initWithContentsOfFile:pathStr];
        if (!preview) {
            preview = [[NSWorkspace sharedWorkspace] iconForFile:pathStr];
        }
        NSPoint loc = [view convertPoint:ev.locationInWindow fromView:nil];
        NSRect dragFrame = NSMakeRect(loc.x - 44.0, loc.y - 32.0, 88.0, 64.0);
        [item setDraggingFrame:dragFrame contents:preview];
        [view beginDraggingSessionWithItems:@[item] event:ev source:gFileDragSource];
    };

    if ([NSThread isMainThread]) {
        startDragBlock();
    } else {
        dispatch_async(dispatch_get_main_queue(), startDragBlock);
    }
    return true;
}

bool ns_request_screen_permission(void) {
    return CGRequestScreenCaptureAccess();
}

float scale_for_display(uint32_t display_id) {
    for (NSScreen *screen in [NSScreen screens]) {
        NSNumber *num = screen.deviceDescription[@"NSScreenNumber"];
        if (num && num.unsignedIntValue == display_id) {
            return (float)screen.backingScaleFactor;
        }
    }
    return 2.0f;
}

char *ns_list_displays_json(void) {
    @autoreleasepool {
        NSMutableArray *arr = [NSMutableArray array];
        CGDirectDisplayID mainId = CGMainDisplayID();
        CGFloat primaryHeight = CGDisplayBounds(mainId).size.height;

        for (NSScreen *screen in [NSScreen screens]) {
            NSNumber *num = screen.deviceDescription[@"NSScreenNumber"];
            if (!num) continue;
            CGDirectDisplayID did = (CGDirectDisplayID)num.unsignedIntValue;
            CGRect bounds = CGDisplayBounds(did);
            NSString *name = screen.localizedName ?: [NSString stringWithFormat:@"Display %u", did];
            (void)primaryHeight;

            [arr addObject:@{
                @"id": @(did),
                @"name": name,
                @"logical_x": @(bounds.origin.x),
                @"logical_y": @(bounds.origin.y),
                @"logical_width": @(bounds.size.width),
                @"logical_height": @(bounds.size.height),
                @"scale_factor": @(screen.backingScaleFactor),
                @"is_primary": [NSNumber numberWithBool:(did == mainId)],
            }];
        }
        return ns_json_from_object(arr);
    }
}

char *ns_list_windows_json(void) {
    @autoreleasepool {
        NSMutableArray *arr = [NSMutableArray array];
        pid_t myPid = getpid();
        pid_t frontPid = 0;
        NSRunningApplication *frontApp = [[NSWorkspace sharedWorkspace] frontmostApplication];
        if (frontApp) {
            frontPid = frontApp.processIdentifier;
        }

        // Collect all active display bounds in CG screen space so we can reject ghost/offscreen floating overlays
        // (e.g., ChatGPT's invisible layer=3 helper window at (665, -262, 1132x2137) that swallows clicks above WeChat!)
        CGRect displayBounds[16];
        int displayCount = 0;
        for (NSScreen *screen in [NSScreen screens]) {
            if (displayCount >= 16) break;
            NSNumber *num = screen.deviceDescription[@"NSScreenNumber"];
            if (!num) continue;
            displayBounds[displayCount++] = CGDisplayBounds((CGDirectDisplayID)num.unsignedIntValue);
        }
        if (displayCount == 0) {
            displayBounds[0] = CGDisplayBounds(CGMainDisplayID());
            displayCount = 1;
        }

        CFArrayRef list = CGWindowListCopyWindowInfo(
            kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
            kCGNullWindowID
        );
        if (!list) return strdup("[]");

        NSArray *windows = CFBridgingRelease(list);
        for (NSDictionary *info in windows) {
            pid_t ownerPid = [info[(id)kCGWindowOwnerPID] intValue];
            if (ownerPid == myPid) continue;

            int layer = [info[(id)kCGWindowLayer] intValue];
            // Include normal windows (0), floating panels/tooltips/popovers (3..101), and menus/dropdowns (101..1000),
            // while skipping desktop wallpaper (layer < 0) and screen-saver / shield layers (> 1000).
            if (layer < 0 || layer > 1000) continue;

            double alpha = [info[(id)kCGWindowAlpha] doubleValue];
            if (alpha <= 0.01) continue;

            CGRect bounds = CGRectZero;
            if (!CGRectMakeWithDictionaryRepresentation((CFDictionaryRef)info[(id)kCGWindowBounds], &bounds)) {
                continue;
            }
            if (bounds.size.width < 20 || bounds.size.height < 20) continue;

            uint32_t wid = [info[(id)kCGWindowNumber] unsignedIntValue];
            NSString *title = info[(id)kCGWindowName] ?: @"";
            NSString *owner = info[(id)kCGWindowOwnerName] ?: @"";

            // Skip invisible WindowServer backdrop/wallpaper & fullscreen Dock desktop overlay
            if ([owner isEqualToString:@"Window Server"]) continue;
            if ([owner isEqualToString:@"Dock"] && [title isEqualToString:@"Desktop Picture"]) continue;
            if ([owner isEqualToString:@"Dock"] && bounds.size.width > 1000 && bounds.size.height > 600) continue;

            // Strictly filter invisible/phantom floating overlays (layer > 0) so background companion helpers
            // (ChatGPT, Electron HUDs, invisible full-height panels) never block real windows beneath them!
            if (layer > 0) {
                CGRect bestDisp = displayBounds[0];
                double bestArea = -1.0;
                for (int i = 0; i < displayCount; i++) {
                    CGRect inter = CGRectIntersection(bounds, displayBounds[i]);
                    double a = CGRectIsNull(inter) ? 0.0 : (inter.size.width * inter.size.height);
                    if (a > bestArea) {
                        bestArea = a;
                        bestDisp = displayBounds[i];
                    }
                }
                // 1) No genuine popup/dropdown/menu is nearly fullscreen or taller/wider than the screen
                if (bounds.size.width > bestDisp.size.width * 0.90 ||
                    bounds.size.height > bestDisp.size.height * 0.90) {
                    continue;
                }
                // 2) Reject phantom overlays sticking far outside display bounds (e.g. y = -262, h = 2137)
                if (bounds.origin.y < bestDisp.origin.y - 40.0 ||
                    CGRectGetMaxY(bounds) > CGRectGetMaxY(bestDisp) + 40.0 ||
                    bounds.origin.x < bestDisp.origin.x - 40.0 ||
                    CGRectGetMaxX(bounds) > CGRectGetMaxX(bestDisp) + 40.0) {
                    continue;
                }
                // 3) Background app's untitled large floating panel (layer 1..24, not system menu 25/101)
                //    is almost always an invisible companion/capture/overlay surface.
                if (layer < 25 && ownerPid != frontPid && title.length == 0 &&
                    (bounds.size.width > 360.0 || bounds.size.height > 360.0)) {
                    continue;
                }
            }

            [arr addObject:@{
                @"id": @(wid),
                @"title": title,
                @"app_name": owner,
                @"owner_pid": @(ownerPid),
                @"logical_x": @(bounds.origin.x),
                @"logical_y": @(bounds.origin.y),
                @"logical_width": @(bounds.size.width),
                @"logical_height": @(bounds.size.height),
                @"layer": @(layer),
            }];
        }
        return ns_json_from_object(arr);
    }
}

static NsImageBuffer cgimage_to_rgba_buffer(CGImageRef cgImage, float scale) {
    NsImageBuffer out = {0};
    if (!cgImage) {
        out.error = strdup("CGImage is null");
        return out;
    }

    size_t w = CGImageGetWidth(cgImage);
    size_t h = CGImageGetHeight(cgImage);
    if (w == 0 || h == 0) {
        out.error = strdup("Captured image has zero dimensions");
        return out;
    }

    size_t byteCount = w * h * 4;
    uint8_t *raw = (uint8_t *)calloc(1, byteCount);
    if (!raw) {
        out.error = strdup("Out of memory allocating RGBA buffer");
        return out;
    }

    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate(
        raw,
        w,
        h,
        8,
        w * 4,
        cs,
        (CGBitmapInfo)(kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big)
    );
    CGColorSpaceRelease(cs);

    if (!ctx) {
        free(raw);
        out.error = strdup("Failed to create CGBitmapContext");
        return out;
    }

    CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), cgImage);
    CGContextRelease(ctx);

    out.data = raw;
    out.len = byteCount;
    out.width = (uint32_t)w;
    out.height = (uint32_t)h;
    out.scale_factor = scale;
    return out;
}

static NsImageBuffer capture_via_sck(uint32_t display_id, bool has_region, CGRect region) {
    @autoreleasepool {
        __block NsImageBuffer result = {0};
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);

        [SCShareableContent getShareableContentExcludingDesktopWindows:NO
                                                   onScreenWindowsOnly:YES
                                                     completionHandler:^(SCShareableContent *content, NSError *err) {
            if (err || !content) {
                result.error = ns_dup_nsstring(err ? err.localizedDescription : @"Failed to fetch SCShareableContent");
                dispatch_semaphore_signal(sem);
                return;
            }

            SCDisplay *targetDisplay = nil;
            for (SCDisplay *d in content.displays) {
                if (d.displayID == display_id) {
                    targetDisplay = d;
                    break;
                }
            }
            if (!targetDisplay) {
                targetDisplay = content.displays.firstObject;
            }
            if (!targetDisplay) {
                result.error = strdup("No displays available in ScreenCaptureKit");
                dispatch_semaphore_signal(sem);
                return;
            }

            // Exclude our own NullShot windows so overlays/toolbars never appear in screenshots or scroll frames
            pid_t myPid = getpid();
            NSMutableArray<SCRunningApplication *> *excludedApps = [NSMutableArray array];
            for (SCRunningApplication *app in content.applications) {
                if (app.processID == myPid) {
                    [excludedApps addObject:app];
                }
            }

            SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:targetDisplay
                                                         excludingApplications:excludedApps
                                                              exceptingWindows:@[]];

            float scale = scale_for_display(targetDisplay.displayID);
            SCStreamConfiguration *cfg = [[SCStreamConfiguration alloc] init];
            cfg.showsCursor = NO;
            cfg.scalesToFit = YES;
            cfg.width = (size_t)MAX(1.0, round((double)targetDisplay.width * scale));
            cfg.height = (size_t)MAX(1.0, round((double)targetDisplay.height * scale));

            double dispLogicalW = (double)targetDisplay.width;
            double dispLogicalH = (double)targetDisplay.height;

            [SCScreenshotManager captureImageWithFilter:filter
                                          configuration:cfg
                                      completionHandler:^(CGImageRef sampleImage, NSError *capErr) {
                if (capErr || !sampleImage) {
                    result.error = ns_dup_nsstring(capErr ? capErr.localizedDescription : @"SCScreenshotManager returned nil");
                } else if (has_region) {
                    // Zero-copy exact pixel-space crop via CGImageCreateWithImageInRect (top-left origin),
                    // immune to SCStreamConfiguration.sourceRect / scalesToFit / Retina notch quirks!
                    size_t imgW = CGImageGetWidth(sampleImage);
                    size_t imgH = CGImageGetHeight(sampleImage);
                    double sx = (dispLogicalW > 0.0) ? ((double)imgW / dispLogicalW) : (double)scale;
                    double sy = (dispLogicalH > 0.0) ? ((double)imgH / dispLogicalH) : (double)scale;
                    CGRect fullBounds = CGRectMake(0.0, 0.0, (double)imgW, (double)imgH);
                    CGRect pxRect = CGRectIntegral(CGRectMake(
                        region.origin.x * sx,
                        region.origin.y * sy,
                        region.size.width * sx,
                        region.size.height * sy
                    ));
                    pxRect = CGRectIntersection(pxRect, fullBounds);
                    if (CGRectIsEmpty(pxRect) || pxRect.size.width < 1.0 || pxRect.size.height < 1.0) {
                        result.error = strdup("Capture region is outside display bounds");
                    } else {
                        CGImageRef cropped = CGImageCreateWithImageInRect(sampleImage, pxRect);
                        if (!cropped) {
                            result.error = strdup("Failed to crop captured display CGImage");
                        } else {
                            result = cgimage_to_rgba_buffer(cropped, (float)sx);
                            CGImageRelease(cropped);
                        }
                    }
                } else {
                    result = cgimage_to_rgba_buffer(sampleImage, scale);
                }
                dispatch_semaphore_signal(sem);
            }];
        }];

        dispatch_time_t timeout = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(8 * NSEC_PER_SEC));
        if (dispatch_semaphore_wait(sem, timeout) != 0) {
            result.error = strdup("Timed out waiting for ScreenCaptureKit");
        }
        return result;
    }
}

NsImageBuffer ns_capture_display(uint32_t display_id) {
    return capture_via_sck(display_id, false, CGRectZero);
}

NsImageBuffer ns_capture_region(uint32_t display_id, float x, float y, float w, float h) {
    return capture_via_sck(display_id, true, CGRectMake(x, y, w, h));
}

bool ns_element_rect_at(float x, float y, float *out_x, float *out_y, float *out_w, float *out_h) {
    if (!AXIsProcessTrusted()) return false;

    AXUIElementRef sysWide = AXUIElementCreateSystemWide();
    if (!sysWide) return false;

    AXUIElementRef elem = NULL;
    AXError err = AXUIElementCopyElementAtPosition(sysWide, x, y, &elem);
    CFRelease(sysWide);
    if (err != kAXErrorSuccess || !elem) return false;

    CFTypeRef posVal = NULL;
    CFTypeRef sizeVal = NULL;
    CGPoint pt = CGPointZero;
    CGSize sz = CGSizeZero;
    bool ok = false;

    if (AXUIElementCopyAttributeValue(elem, kAXPositionAttribute, &posVal) == kAXErrorSuccess &&
        AXUIElementCopyAttributeValue(elem, kAXSizeAttribute, &sizeVal) == kAXErrorSuccess) {
        if (AXValueGetValue((AXValueRef)posVal, kAXValueTypeCGPoint, &pt) &&
            AXValueGetValue((AXValueRef)sizeVal, kAXValueTypeCGSize, &sz)) {
            if (sz.width >= 16 && sz.height >= 16) {
                *out_x = (float)pt.x;
                *out_y = (float)pt.y;
                *out_w = (float)sz.width;
                *out_h = (float)sz.height;
                ok = true;
            }
        }
    }

    if (posVal) CFRelease(posVal);
    if (sizeVal) CFRelease(sizeVal);
    CFRelease(elem);
    return ok;
}

static bool ax_read_element_rect(AXUIElementRef elem, CGRect *outRect) {
    if (!elem || !outRect) return false;
    CFTypeRef posVal = NULL;
    CFTypeRef sizeVal = NULL;
    CGPoint pt = CGPointZero;
    CGSize sz = CGSizeZero;
    bool ok = false;
    if (AXUIElementCopyAttributeValue(elem, kAXPositionAttribute, &posVal) == kAXErrorSuccess &&
        AXUIElementCopyAttributeValue(elem, kAXSizeAttribute, &sizeVal) == kAXErrorSuccess) {
        if (AXValueGetValue((AXValueRef)posVal, kAXValueTypeCGPoint, &pt) &&
            AXValueGetValue((AXValueRef)sizeVal, kAXValueTypeCGSize, &sz)) {
            if (isfinite(pt.x) && isfinite(pt.y) && isfinite(sz.width) && isfinite(sz.height) &&
                sz.width >= 16.0 && sz.height >= 16.0 && sz.width < 20000.0 && sz.height < 20000.0) {
                *outRect = CGRectMake(pt.x, pt.y, sz.width, sz.height);
                ok = true;
            }
        }
    }
    if (posVal) CFRelease(posVal);
    if (sizeVal) CFRelease(sizeVal);
    return ok;
}

static bool ax_is_structural_container(AXUIElementRef elem, CGRect r) {
    CFTypeRef roleVal = NULL;
    NSString *role = nil;
    if (AXUIElementCopyAttributeValue(elem, kAXRoleAttribute, &roleVal) == kAXErrorSuccess && roleVal) {
        if (CFGetTypeID(roleVal) == CFStringGetTypeID()) {
            role = (__bridge NSString *)roleVal;
        }
    }

    bool keep = false;
    if (role) {
        // Explicit macOS popups / menus / dialogs / toolbars
        if ([role isEqualToString:@"AXMenu"] ||
            [role isEqualToString:@"AXPopover"] ||
            [role isEqualToString:@"AXSheet"] ||
            [role isEqualToString:@"AXDialog"] ||
            [role isEqualToString:@"AXDrawer"] ||
            [role isEqualToString:@"AXToolbar"]) {
            keep = (r.size.width >= 120.0 && r.size.height >= 40.0);
        }
        // Major structural content panes (browser viewport, sidebar outline, scroll panes, tables, split views)
        else if ([role isEqualToString:@"AXWebArea"] ||
                 [role isEqualToString:@"AXScrollArea"] ||
                 [role isEqualToString:@"AXOutline"] ||
                 [role isEqualToString:@"AXTable"] ||
                 [role isEqualToString:@"AXList"] ||
                 [role isEqualToString:@"AXTabGroup"] ||
                 [role isEqualToString:@"AXSplitGroup"]) {
            keep = (r.size.width >= 150.0 && r.size.height >= 90.0);
        }
        // Generic AXGroup (Electron / React / SwiftUI panels): require large layout size
        // so individual chat messages, cards, text rows, and Qt leaf widgets are NEVER snapped!
        else if ([role isEqualToString:@"AXGroup"] || [role isEqualToString:@"AXWindow"]) {
            keep = (r.size.width >= 240.0 && r.size.height >= 160.0);
        }
    }

    if (roleVal) CFRelease(roleVal);
    return keep;
}

char *ns_element_hierarchy_at_json(int32_t owner_pid, float x, float y) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || owner_pid <= 0) {
            return strdup("[]");
        }
        // Query the target app PID directly so we 100% penetrate NullShot's own fullscreen overlay!
        AXUIElementRef appElem = AXUIElementCreateApplication((pid_t)owner_pid);
        if (!appElem) return strdup("[]");
        AXUIElementSetMessagingTimeout(appElem, 0.10f);

        AXUIElementRef hitElem = NULL;
        AXError err = AXUIElementCopyElementAtPosition(appElem, x, y, &hitElem);
        CFRelease(appElem);
        if (err != kAXErrorSuccess || !hitElem) {
            return strdup("[]");
        }

        NSMutableArray *rects = [NSMutableArray array];
        CGRect prevRect = CGRectZero;
        BOOL hasPrev = NO;

        AXUIElementRef cur = hitElem; // ownership held; released at end of loop step
        for (int depth = 0; depth < 20 && cur != NULL; depth++) {
            CGRect r = CGRectZero;
            if (ax_read_element_rect(cur, &r) && ax_is_structural_container(cur, r)) {
                // Keep only structural containers that enclose the cursor and meaningfully differ from previous level
                if (x >= r.origin.x - 4.0 && x <= r.origin.x + r.size.width + 4.0 &&
                    y >= r.origin.y - 4.0 && y <= r.origin.y + r.size.height + 4.0) {
                    BOOL distinct = !hasPrev
                        || fabs(r.origin.x - prevRect.origin.x) > 14.0
                        || fabs(r.origin.y - prevRect.origin.y) > 14.0
                        || fabs(r.size.width - prevRect.size.width) > 20.0
                        || fabs(r.size.height - prevRect.size.height) > 20.0;
                    if (distinct) {
                        [rects addObject:@{
                            @"x": @(r.origin.x),
                            @"y": @(r.origin.y),
                            @"w": @(r.size.width),
                            @"h": @(r.size.height),
                        }];
                        prevRect = r;
                        hasPrev = YES;
                    }
                }
            }

            CFTypeRef parentVal = NULL;
            AXError pErr = AXUIElementCopyAttributeValue(cur, kAXParentAttribute, &parentVal);
            CFRelease(cur);
            if (pErr == kAXErrorSuccess && parentVal && CFGetTypeID(parentVal) == AXUIElementGetTypeID()) {
                cur = (AXUIElementRef)parentVal;
            } else {
                if (parentVal) CFRelease(parentVal);
                cur = NULL;
            }
        }
        if (cur) CFRelease(cur);

        return ns_json_from_object(rects);
    }
}

static CGImageRef create_cgimage_from_rgba(const uint8_t *rgba, uint32_t width, uint32_t height) {
    size_t len = (size_t)width * (size_t)height * 4;
    CFDataRef data = CFDataCreate(kCFAllocatorDefault, rgba, (CFIndex)len);
    if (!data) return NULL;
    CGDataProviderRef provider = CGDataProviderCreateWithCFData(data);
    CFRelease(data);
    if (!provider) return NULL;

    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) cs = CGColorSpaceCreateDeviceRGB();
    CGImageRef img = CGImageCreate(
        width,
        height,
        8,
        32,
        (size_t)width * 4,
        cs,
        (CGBitmapInfo)(kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big),
        provider,
        NULL,
        false,
        kCGRenderingIntentDefault
    );
    CGColorSpaceRelease(cs);
    CGDataProviderRelease(provider);
    return img;
}

static char *recognize_text_impl(const uint8_t *rgba, uint32_t width, uint32_t height, bool fast_mode) {
    @autoreleasepool {
        if (!rgba || width == 0 || height == 0) return strdup("[]");
        CGImageRef cgImg = create_cgimage_from_rgba(rgba, width, height);
        if (!cgImg) return strdup("[]");

        NSMutableArray *results = [NSMutableArray array];
        VNRecognizeTextRequest *req = [[VNRecognizeTextRequest alloc] initWithCompletionHandler:^(VNRequest *request, NSError *error) {
            if (error) return;
            for (VNRecognizedTextObservation *obs in request.results) {
                VNRecognizedText *top = [[obs topCandidates:1] firstObject];
                if (!top || top.string.length == 0) continue;

                // Vision normalized coordinates have bottom-left origin; convert to top-left physical px
                CGRect bb = obs.boundingBox;
                int32_t px = (int32_t)floor(bb.origin.x * (double)width);
                int32_t py = (int32_t)floor((1.0 - bb.origin.y - bb.size.height) * (double)height);
                uint32_t pw = (uint32_t)ceil(bb.size.width * (double)width);
                uint32_t ph = (uint32_t)ceil(bb.size.height * (double)height);

                // Extract token-level bounding boxes via Vision boundingBoxForRange: for word-precise redaction!
                NSString *str = top.string;
                NSUInteger len16 = str.length;
                NSMutableArray *spans = [NSMutableArray array];
                NSCharacterSet *seps = [NSCharacterSet characterSetWithCharactersInString:@" \t\r\n=,:;|()[]{}<>\"'"];
                NSUInteger idx = 0;
                while (idx < len16) {
                    while (idx < len16 && [seps characterIsMember:[str characterAtIndex:idx]]) {
                        idx++;
                    }
                    NSUInteger start = idx;
                    while (idx < len16 && ![seps characterIsMember:[str characterAtIndex:idx]]) {
                        idx++;
                    }
                    if (idx > start) {
                        NSRange tokRange = NSMakeRange(start, idx - start);
                        NSError *boxErr = nil;
                        VNRectangleObservation *boxObs = [top boundingBoxForRange:tokRange error:&boxErr];
                        if (boxObs && !boxErr) {
                            CGRect sb = boxObs.boundingBox;
                            int32_t sx = (int32_t)floor(sb.origin.x * (double)width);
                            int32_t sy = (int32_t)floor((1.0 - sb.origin.y - sb.size.height) * (double)height);
                            uint32_t sw = (uint32_t)ceil(sb.size.width * (double)width);
                            uint32_t sh = (uint32_t)ceil(sb.size.height * (double)height);
                            if (sw >= 2 && sh >= 2) {
                                [spans addObject:@{
                                    @"start_utf16": @(start),
                                    @"end_utf16": @(idx),
                                    @"rect": @{
                                        @"x": @(sx),
                                        @"y": @(sy),
                                        @"width": @(sw),
                                        @"height": @(sh),
                                    },
                                }];
                            }
                        }
                    }
                }

                [results addObject:@{
                    @"text": str,
                    @"rect": @{
                        @"x": @(px),
                        @"y": @(py),
                        @"width": @(pw),
                        @"height": @(ph),
                    },
                    @"confidence": @(top.confidence),
                    @"spans": spans,
                }];
            }
        }];

        if (@available(macOS 13.0, *)) {
            req.revision = VNRecognizeTextRequestRevision3;
        }
        if (fast_mode) {
            req.recognitionLevel = VNRequestTextRecognitionLevelFast;
            req.usesLanguageCorrection = NO;
            req.recognitionLanguages = @[@"en-US"];
        } else {
            req.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
            req.usesLanguageCorrection = YES;
            req.recognitionLanguages = @[@"zh-Hans", @"en-US"];
        }

        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:cgImg options:@{}];
        NSError *err = nil;
        [handler performRequests:@[req] error:&err];
        CGImageRelease(cgImg);

        return ns_json_from_object(results);
    }
}

char *ns_recognize_text_json(const uint8_t *rgba, uint32_t width, uint32_t height) {
    return recognize_text_impl(rgba, width, height, false);
}

char *ns_recognize_text_fast_json(const uint8_t *rgba, uint32_t width, uint32_t height) {
    return recognize_text_impl(rgba, width, height, true);
}

char *ns_detect_barcodes_json(const uint8_t *rgba, uint32_t width, uint32_t height) {
    @autoreleasepool {
        if (!rgba || width == 0 || height == 0) return strdup("[]");
        CGImageRef cgImg = create_cgimage_from_rgba(rgba, width, height);
        if (!cgImg) return strdup("[]");

        NSMutableArray *results = [NSMutableArray array];
        VNDetectBarcodesRequest *req = [[VNDetectBarcodesRequest alloc] initWithCompletionHandler:^(VNRequest *request, NSError *error) {
            if (error) return;
            for (VNBarcodeObservation *obs in request.results) {
                if (!obs.payloadStringValue || obs.payloadStringValue.length == 0) continue;
                CGRect bb = obs.boundingBox;
                int32_t px = (int32_t)floor(bb.origin.x * (double)width);
                int32_t py = (int32_t)floor((1.0 - bb.origin.y - bb.size.height) * (double)height);
                uint32_t pw = (uint32_t)ceil(bb.size.width * (double)width);
                uint32_t ph = (uint32_t)ceil(bb.size.height * (double)height);
                [results addObject:@{
                    @"payload": obs.payloadStringValue,
                    @"symbology": obs.symbology ?: @"unknown",
                    @"rect": @{
                        @"x": @(px),
                        @"y": @(py),
                        @"width": @(pw),
                        @"height": @(ph),
                    },
                }];
            }
        }];

        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:cgImg options:@{}];
        NSError *err = nil;
        [handler performRequests:@[req] error:&err];
        CGImageRelease(cgImg);

        return ns_json_from_object(results);
    }
}

bool ns_copy_png_to_clipboard(const uint8_t *png_bytes, size_t len) {
    @autoreleasepool {
        if (!png_bytes || len == 0) return false;
        NSData *pngData = [NSData dataWithBytes:png_bytes length:len];
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        [pb clearContents];

        NSPasteboardItem *item = [[NSPasteboardItem alloc] init];
        [item setData:pngData forType:NSPasteboardTypePNG];

        NSImage *img = [[NSImage alloc] initWithData:pngData];
        if (img) {
            NSData *tiff = [img TIFFRepresentation];
            if (tiff) {
                [item setData:tiff forType:NSPasteboardTypeTIFF];
            }
        }
        return [pb writeObjects:@[item]];
    }
}

bool ns_copy_text_to_clipboard(const char *utf8_text) {
    @autoreleasepool {
        if (!utf8_text) return false;
        NSString *str = [NSString stringWithUTF8String:utf8_text];
        if (!str) return false;
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        [pb clearContents];
        return [pb setString:str forType:NSPasteboardTypeString];
    }
}

volatile BOOL gScrollNeedInitialWarp = NO;
volatile BOOL gScrollHudActive = NO;
NSRect gScrollHudFrameCG = {{0, 0}, {0, 0}};
NSRect gScrollRegionCG = {{0, 0}, {0, 0}};

bool ns_inject_scroll(float logical_x, float logical_y, int32_t delta_px) {
    // macOS silently drops CGEventPost when Accessibility permission is not granted!
    if (!AXIsProcessTrusted()) {
        return false;
    }

    CGPoint pt = CGPointMake(logical_x, logical_y);

    // One-time cursor move into the scrollable region right after enabling Auto-Scroll
    // (otherwise the cursor is still sitting on top of our "Auto: On" HUD button!).
    if (gScrollNeedInitialWarp) {
        gScrollNeedInitialWarp = NO;
        CGWarpMouseCursorPosition(pt);
        CGAssociateMouseAndMouseCursorPosition(true);
        usleep(16000); // 16ms one-time settle so WindowServer hit-tests the target window
    } else if (gScrollHudActive) {
        // Check real cursor position without EVER modifying or locking it!
        // If user moved cursor onto the HUD or outside the selected scroll region,
        // skip scrolling so we NEVER fight their mouse or scroll another window.
        CGEventRef curEv = CGEventCreate(NULL);
        if (curEv) {
            CGPoint curPt = CGEventGetLocation(curEv);
            CFRelease(curEv);
            NSPoint p = NSMakePoint(curPt.x, curPt.y);
            if (NSPointInRect(p, NSInsetRect(gScrollHudFrameCG, -12.0, -12.0))) {
                return true;
            }
            if (gScrollRegionCG.size.width > 1.0 && !NSPointInRect(p, gScrollRegionCG)) {
                return true;
            }
        }
    }

    // Reuse a single HID event source for ultra-low-overhead 60Hz continuous pixel scrolling.
    // CRITICAL: Do NOT call CGEventSetLocation() on scroll events — macOS warps/locks the
    // physical cursor to that location on every event, making the mouse impossible to move!
    static CGEventSourceRef sScrollSrc = NULL;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        sScrollSrc = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    });

    CGEventRef scroll = CGEventCreateScrollWheelEvent(sScrollSrc, kCGScrollEventUnitPixel, 1, delta_px);
    if (!scroll) return false;
    CGEventSetIntegerValueField(scroll, kCGScrollWheelEventIsContinuous, 1);
    CGEventSetIntegerValueField(scroll, kCGScrollWheelEventPointDeltaAxis1, delta_px);
    CGEventSetDoubleValueField(scroll, kCGScrollWheelEventFixedPtDeltaAxis1, (double)delta_px);
    CGEventPost(kCGSessionEventTap, scroll);
    CFRelease(scroll);
    return true;
}

