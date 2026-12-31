#import "macos_bridge.h"

#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreServices/CoreServices.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <ServiceManagement/ServiceManagement.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <Vision/Vision.h>
#import <Security/SecRandom.h>

static char *ns_dup_nsstring(NSString *str) {
    if (!str) return NULL;
    const char *utf8 = [str UTF8String];
    if (!utf8) return NULL;
    return strdup(utf8);
}

static char *ns_json_from_object(id obj) {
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

void ns_set_pin_window_click_through(const char *title, bool click_through) {
    if (!title) return;
    NSString *target = [NSString stringWithUTF8String:title];
    dispatch_async(dispatch_get_main_queue(), ^{
        for (NSWindow *win in [NSApp windows]) {
            if ([win.title isEqualToString:target]) {
                win.ignoresMouseEvents = click_through ? YES : NO;
            }
        }
    });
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

static float scale_for_display(uint32_t display_id) {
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
            if (layer < 0 || layer > 25) continue;

            double alpha = [info[(id)kCGWindowAlpha] doubleValue];
            if (alpha <= 0.01) continue;

            CGRect bounds = CGRectZero;
            if (!CGRectMakeWithDictionaryRepresentation((CFDictionaryRef)info[(id)kCGWindowBounds], &bounds)) {
                continue;
            }
            if (bounds.size.width < 24 || bounds.size.height < 24) continue;

            uint32_t wid = [info[(id)kCGWindowNumber] unsignedIntValue];
            NSString *title = info[(id)kCGWindowName] ?: @"";
            NSString *owner = info[(id)kCGWindowOwnerName] ?: @"";

            [arr addObject:@{
                @"id": @(wid),
                @"title": title,
                @"app_name": owner,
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

                [results addObject:@{
                    @"text": top.string,
                    @"rect": @{
                        @"x": @(px),
                        @"y": @(py),
                        @"width": @(pw),
                        @"height": @(ph),
                    },
                    @"confidence": @(top.confidence),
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

bool ns_inject_scroll(float logical_x, float logical_y, int32_t delta_lines) {
    CGPoint pt = CGPointMake(logical_x, logical_y);
    CGEventRef move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, pt, kCGMouseButtonLeft);
    if (move) {
        CGEventPost(kCGHIDEventTap, move);
        CFRelease(move);
    }
    CGEventRef scroll = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitLine, 1, delta_lines);
    if (!scroll) return false;
    CGEventSetLocation(scroll, pt);
    CGEventPost(kCGHIDEventTap, scroll);
    CFRelease(scroll);
    return true;
}

char *ns_list_microphones_json(void) {
    @autoreleasepool {
        NSMutableArray *arr = [NSMutableArray array];
        AVCaptureDevice *def = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeAudio];
        NSString *defId = def.uniqueID ?: @"";

        NSMutableArray<AVCaptureDeviceType> *types = [NSMutableArray arrayWithObject:AVCaptureDeviceTypeMicrophone];
        if (@available(macOS 14.0, *)) {
            [types addObject:AVCaptureDeviceTypeExternal];
        }
        AVCaptureDeviceDiscoverySession *disc =
            [AVCaptureDeviceDiscoverySession discoverySessionWithDeviceTypes:types
                                                                   mediaType:AVMediaTypeAudio
                                                                    position:AVCaptureDevicePositionUnspecified];
        for (AVCaptureDevice *d in disc.devices) {
            [arr addObject:@{
                @"id": d.uniqueID ?: @"",
                @"name": d.localizedName ?: @"Microphone",
                @"is_default": [NSNumber numberWithBool:[d.uniqueID isEqualToString:defId]],
            }];
        }
        return ns_json_from_object(arr);
    }
}

char *ns_list_cameras_json(void) {
    @autoreleasepool {
        NSMutableArray *arr = [NSMutableArray array];
        AVCaptureDevice *def = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
        NSString *defId = def.uniqueID ?: @"";

        NSMutableArray<AVCaptureDeviceType> *types =
            [NSMutableArray arrayWithObject:AVCaptureDeviceTypeBuiltInWideAngleCamera];
        if (@available(macOS 14.0, *)) {
            [types addObject:AVCaptureDeviceTypeExternal];
            [types addObject:AVCaptureDeviceTypeContinuityCamera];
        }
        AVCaptureDeviceDiscoverySession *disc =
            [AVCaptureDeviceDiscoverySession discoverySessionWithDeviceTypes:types
                                                                   mediaType:AVMediaTypeVideo
                                                                    position:AVCaptureDevicePositionUnspecified];
        for (AVCaptureDevice *d in disc.devices) {
            [arr addObject:@{
                @"id": d.uniqueID ?: @"",
                @"name": d.localizedName ?: @"Camera",
                @"is_default": [NSNumber numberWithBool:[d.uniqueID isEqualToString:defId]],
            }];
        }
        return ns_json_from_object(arr);
    }
}

void ns_request_mic_permission(void) {
    AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
    if (st == AVAuthorizationStatusNotDetermined) {
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted) {
            (void)granted;
        }];
    }
}

void ns_request_camera_permission(void) {
    AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    if (st == AVAuthorizationStatusNotDetermined) {
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo completionHandler:^(BOOL granted) {
            (void)granted;
        }];
    }
}

// ---------------------------------------------------------------------------
// Hardware-accelerated ScreenCaptureKit + VideoToolbox MP4 Recorder with Live Redaction
// ---------------------------------------------------------------------------

@protocol NullShotCamPipTarget <NSObject>
@property (nonatomic, strong) NSLock *camLock;
@property (nonatomic, assign) double camPipNormCx;
@property (nonatomic, assign) double camPipNormCy;
@property (nonatomic, assign) double camPipDiamRatio;
@end

@interface NullShotMp4Recorder : NSObject <SCStreamOutput, SCStreamDelegate, AVCaptureVideoDataOutputSampleBufferDelegate, NullShotCamPipTarget>
@property (nonatomic, strong) SCStream *stream;
@property (nonatomic, strong) AVAssetWriter *writer;
@property (nonatomic, strong) AVAssetWriterInput *videoInput;
@property (nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor *pixelAdaptor;
@property (nonatomic, strong) AVAssetWriterInput *audioInput;
@property (nonatomic, strong) AVAssetWriterInput *micInput;
@property (nonatomic, strong) dispatch_queue_t sampleQueue;
@property (nonatomic, strong) AVCaptureSession *camSession;
@property (nonatomic, strong) dispatch_queue_t camQueue;
@property (nonatomic, strong) NSLock *camLock;
@property (nonatomic, assign) CVPixelBufferRef latestCamPixelBuffer;
@property (nonatomic, assign) BOOL hasCamera;
@property (nonatomic, assign) BOOL showKeystrokes;
@property (nonatomic, strong) NSPanel *camPreviewPanel;
@property (nonatomic, assign) double camPipNormCx;
@property (nonatomic, assign) double camPipNormCy;
@property (nonatomic, assign) double camPipDiamRatio;
@property (nonatomic, copy) NSString *outputPath;
@property (nonatomic, assign) BOOL recording;
@property (nonatomic, assign) BOOL paused;
@property (nonatomic, assign) BOOL sessionStarted;
@property (nonatomic, assign) CMTime firstPts;
@property (nonatomic, assign) CMTime pausedOffset;
@property (nonatomic, assign) CMTime pauseStartPts;
@property (nonatomic, assign) BOOL hasPauseStart;
@property (nonatomic, assign) uint64_t framesWritten;
@property (nonatomic, assign) uint64_t startMonotonicMs;
@property (nonatomic, assign) uint64_t pausedAccumMs;
@property (nonatomic, assign) uint64_t pauseEnteredMs;
@property (nonatomic, assign) NsLiveRedaction *redactions;
@property (nonatomic, assign) size_t redactionCount;
@property (nonatomic, assign) uint8_t *watermarkRgba;
@property (nonatomic, assign) size_t watermarkW;
@property (nonatomic, assign) size_t watermarkH;
@property (nonatomic, assign) size_t outWidth;
@property (nonatomic, assign) size_t outHeight;
@end

static uint64_t now_monotonic_ms(void) {
    return (uint64_t)(CACurrentMediaTime() * 1000.0);
}

// ── Live Keystroke HUD Monitor & Cached Pill Compositor (shared by MP4 & GIF recorders) ──
static NSLock *gKeyHudLock = nil;
static id gKeyGlobalMonitor = nil;
static id gKeyLocalMonitor = nil;
static NSString *gKeyText = nil;
static uint64_t gKeyExpireMs = 0;
static uint8_t *gKeyPillRgba = NULL;
static size_t gKeyPillW = 0;
static size_t gKeyPillH = 0;
static NSString *gKeyPillRenderedText = nil;

static NSString *format_keystroke_event(NSEvent *ev) {
    NSEventModifierFlags mods = ev.modifierFlags;
    NSMutableString *out = [NSMutableString string];
    if (mods & NSEventModifierFlagControl) [out appendString:@"⌃"];
    if (mods & NSEventModifierFlagOption)  [out appendString:@"⌥"];
    if (mods & NSEventModifierFlagShift)   [out appendString:@"⇧"];
    if (mods & NSEventModifierFlagCommand) [out appendString:@"⌘"];

    NSString *keyPart = nil;
    switch (ev.keyCode) {
        case 36: case 76: keyPart = @"⏎"; break;
        case 48: keyPart = @"⇥"; break;
        case 49: keyPart = @"Space"; break;
        case 51: keyPart = @"⌫"; break;
        case 53: keyPart = @"Esc"; break;
        case 117: keyPart = @"⌦"; break;
        case 123: keyPart = @"←"; break;
        case 124: keyPart = @"→"; break;
        case 125: keyPart = @"↓"; break;
        case 126: keyPart = @"↑"; break;
        case 122: keyPart = @"F1"; break;
        case 120: keyPart = @"F2"; break;
        case 99:  keyPart = @"F3"; break;
        case 118: keyPart = @"F4"; break;
        case 96:  keyPart = @"F5"; break;
        case 97:  keyPart = @"F6"; break;
        case 98:  keyPart = @"F7"; break;
        case 100: keyPart = @"F8"; break;
        case 101: keyPart = @"F9"; break;
        case 109: keyPart = @"F10"; break;
        case 103: keyPart = @"F11"; break;
        case 111: keyPart = @"F12"; break;
        default: {
            NSString *chars = ev.charactersIgnoringModifiers;
            if (chars.length > 0) {
                keyPart = [chars uppercaseString];
            }
            break;
        }
    }
    if (!keyPart || keyPart.length == 0) return nil;
    // Show shortcut combos, special keys, or single keypresses cleanly
    if (out.length > 0 && keyPart.length > 1) {
        [out appendFormat:@" %@", keyPart];
    } else {
        [out appendString:keyPart];
    }
    return out;
}

static void render_keystroke_pill_locked(NSString *text) {
    if (gKeyPillRgba) { free(gKeyPillRgba); gKeyPillRgba = NULL; }
    gKeyPillW = 0; gKeyPillH = 0;
    gKeyPillRenderedText = [text copy];
    if (!text || text.length == 0) return;

    NSFont *font = [NSFont monospacedSystemFontOfSize:26.0 weight:NSFontWeightBold];
    NSDictionary *attrs = @{
        NSFontAttributeName: font,
        NSForegroundColorAttributeName: [NSColor whiteColor],
    };
    NSSize ts = [text sizeWithAttributes:attrs];
    size_t w = (size_t)MAX(88.0, MIN(480.0, ceil(ts.width) + 44.0));
    size_t h = 54;
    uint8_t *buf = (uint8_t *)calloc(w * h * 4, 1);
    if (!buf) return;

    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef cg = CGBitmapContextCreate(
        buf, w, h, 8, w * 4, cs,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big
    );
    CGColorSpaceRelease(cs);
    if (!cg) { free(buf); return; }

    NSGraphicsContext *nsCtx = [NSGraphicsContext graphicsContextWithCGContext:cg flipped:NO];
    [NSGraphicsContext saveGraphicsState];
    [NSGraphicsContext setCurrentContext:nsCtx];

    NSRect r = NSMakeRect(1, 1, (CGFloat)w - 2, (CGFloat)h - 2);
    NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:r xRadius:13.0 yRadius:13.0];
    [[NSColor colorWithCalibratedRed:0.08 green:0.09 blue:0.12 alpha:0.86] setFill];
    [path fill];
    [[NSColor colorWithCalibratedWhite:1.0 alpha:0.24] setStroke];
    [path setLineWidth:1.6];
    [path stroke];

    NSPoint tp = NSMakePoint(((CGFloat)w - ts.width) * 0.5, ((CGFloat)h - ts.height) * 0.5 - 1.0);
    [text drawAtPoint:tp withAttributes:attrs];

    [NSGraphicsContext restoreGraphicsState];
    CGContextRelease(cg);

    gKeyPillRgba = buf;
    gKeyPillW = w;
    gKeyPillH = h;
}

static void ns_keystroke_record_event(NSEvent *ev) {
    NSString *lbl = format_keystroke_event(ev);
    if (!lbl || lbl.length == 0) return;
    if (!gKeyHudLock) return;
    [gKeyHudLock lock];
    gKeyText = lbl;
    gKeyExpireMs = now_monotonic_ms() + 1650;
    if (![lbl isEqualToString:gKeyPillRenderedText]) {
        render_keystroke_pill_locked(lbl);
    }
    [gKeyHudLock unlock];
}

static void ns_keystroke_hud_start(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gKeyHudLock) gKeyHudLock = [[NSLock alloc] init];
        [gKeyHudLock lock];
        gKeyText = nil;
        gKeyExpireMs = 0;
        [gKeyHudLock unlock];
        if (!gKeyGlobalMonitor) {
            gKeyGlobalMonitor = [NSEvent addGlobalMonitorForEventsMatchingMask:NSEventMaskKeyDown
                                                                       handler:^(NSEvent *ev) {
                ns_keystroke_record_event(ev);
            }];
        }
        if (!gKeyLocalMonitor) {
            gKeyLocalMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown
                                                                     handler:^NSEvent *(NSEvent *ev) {
                ns_keystroke_record_event(ev);
                return ev;
            }];
        }
    });
}

static void ns_keystroke_hud_stop(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gKeyGlobalMonitor) { [NSEvent removeMonitor:gKeyGlobalMonitor]; gKeyGlobalMonitor = nil; }
        if (gKeyLocalMonitor) { [NSEvent removeMonitor:gKeyLocalMonitor]; gKeyLocalMonitor = nil; }
        if (gKeyHudLock) {
            [gKeyHudLock lock];
            gKeyText = nil;
            gKeyExpireMs = 0;
            if (gKeyPillRgba) { free(gKeyPillRgba); gKeyPillRgba = NULL; }
            gKeyPillW = 0; gKeyPillH = 0; gKeyPillRenderedText = nil;
            [gKeyHudLock unlock];
        }
    });
}

static void composite_keystroke_pill_bgra(uint8_t *dstBase, size_t dstW, size_t dstH, size_t dstStride) {
    if (!gKeyHudLock) return;
    uint64_t now = now_monotonic_ms();
    [gKeyHudLock lock];
    if (!gKeyPillRgba || gKeyPillW == 0 || gKeyPillH == 0 || now >= gKeyExpireMs) {
        [gKeyHudLock unlock];
        return;
    }
    double fade = (gKeyExpireMs - now < 300) ? ((double)(gKeyExpireMs - now) / 300.0) : 1.0;
    size_t pw = gKeyPillW, ph = gKeyPillH;
    // Scale pill gently for smaller GIF/video frames
    double scale = (dstW < 700) ? 0.72 : 1.0;
    size_t outW = (size_t)MAX(16.0, round(pw * scale));
    size_t outH = (size_t)MAX(16.0, round(ph * scale));
    if (outW + 16 < dstW && outH + 24 < dstH) {
        size_t ox = (dstW - outW) / 2;
        size_t oy = dstH - outH - MAX((size_t)18, dstH / 16);
        for (size_t y = 0; y < outH; y++) {
            size_t sy = MIN(ph - 1, (size_t)((double)y / scale));
            uint8_t *dRow = dstBase + (oy + y) * dstStride + ox * 4;
            const uint8_t *sRow = gKeyPillRgba + sy * pw * 4;
            for (size_t x = 0; x < outW; x++) {
                size_t sx = MIN(pw - 1, (size_t)((double)x / scale));
                const uint8_t *s = sRow + sx * 4;
                uint32_t a = (uint32_t)round((double)s[3] * fade);
                if (a == 0) continue;
                uint8_t *d = dRow + x * 4;
                uint32_t inv = 255 - a;
                // Source is premultiplied RGBA; convert to BGRA over opaque dst
                d[0] = (uint8_t)MIN(255u, (uint32_t)round(s[2] * fade) + (d[0] * inv + 127) / 255);
                d[1] = (uint8_t)MIN(255u, (uint32_t)round(s[1] * fade) + (d[1] * inv + 127) / 255);
                d[2] = (uint8_t)MIN(255u, (uint32_t)round(s[0] * fade) + (d[2] * inv + 127) / 255);
                d[3] = 255;
            }
        }
    }
    [gKeyHudLock unlock];
}

static void burn_live_redactions_bgra(
    uint8_t *base,
    size_t width,
    size_t height,
    size_t bytesPerRow,
    const NsLiveRedaction *redactions,
    size_t count
) {
    for (size_t i = 0; i < count; i++) {
        NsLiveRedaction r = redactions[i];
        int32_t x0 = MAX(0, r.x);
        int32_t y0 = MAX(0, r.y);
        int32_t x1 = MIN((int32_t)width, r.x + (int32_t)r.width);
        int32_t y1 = MIN((int32_t)height, r.y + (int32_t)r.height);
        if (x1 <= x0 || y1 <= y0) continue;

        if (!r.fake_mosaic) {
            for (int32_t y = y0; y < y1; y++) {
                uint8_t *row = base + (size_t)y * bytesPerRow;
                for (int32_t x = x0; x < x1; x++) {
                    uint8_t *px = row + (size_t)x * 4;
                    px[0] = r.b;
                    px[1] = r.g;
                    px[2] = r.r;
                    px[3] = 255;
                }
            }
        } else {
            // Zero-info CSPRNG fake mosaic burned directly in BGRA before VideoToolbox sees the frame
            const int32_t block = 14;
            for (int32_t by = y0; by < y1; by += block) {
                int32_t bh = MIN(block, y1 - by);
                for (int32_t bx = x0; bx < x1; bx += block) {
                    int32_t bw = MIN(block, x1 - bx);
                    uint8_t rnd[3] = {0};
                    (void)SecRandomCopyBytes(kSecRandomDefault, 3, rnd);
                    uint8_t lum = (uint8_t)(40 + (rnd[0] % 150));
                    uint8_t cb = (uint8_t)MIN(255, MAX(0, (int)lum + ((int)rnd[1] % 24) - 12));
                    uint8_t cg = (uint8_t)MIN(255, MAX(0, (int)lum + ((int)rnd[2] % 24) - 12));
                    uint8_t cr = lum;
                    for (int32_t y = by; y < by + bh; y++) {
                        uint8_t *row = base + (size_t)y * bytesPerRow;
                        for (int32_t x = bx; x < bx + bw; x++) {
                            uint8_t *px = row + (size_t)x * 4;
                            px[0] = cb;
                            px[1] = cg;
                            px[2] = cr;
                            px[3] = 255;
                        }
                    }
                }
            }
        }
    }
}

static void blend_watermark_rgba_onto_bgra(
    uint8_t *dstBase,
    size_t dstW,
    size_t dstH,
    size_t dstStride,
    const uint8_t *wmRgba,
    size_t wmW,
    size_t wmH
) {
    if (!wmRgba || wmW == 0 || wmH == 0 || dstW == 0 || dstH == 0) return;
    if (wmW == dstW && wmH == dstH) {
        for (size_t y = 0; y < dstH; y++) {
            uint8_t *dRow = dstBase + y * dstStride;
            const uint8_t *sRow = wmRgba + y * wmW * 4;
            for (size_t x = 0; x < dstW; x++) {
                const uint8_t *s = sRow + x * 4;
                uint32_t a = s[3];
                if (a == 0) continue;
                uint8_t *d = dRow + x * 4;
                if (a == 255) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = 255;
                } else {
                    uint32_t inv = 255 - a;
                    d[0] = (uint8_t)((s[2] * a + d[0] * inv + 127) / 255);
                    d[1] = (uint8_t)((s[1] * a + d[1] * inv + 127) / 255);
                    d[2] = (uint8_t)((s[0] * a + d[2] * inv + 127) / 255);
                    d[3] = 255;
                }
            }
        }
    } else {
        for (size_t y = 0; y < dstH; y++) {
            size_t sy = (y * wmH) / dstH;
            uint8_t *dRow = dstBase + y * dstStride;
            const uint8_t *sRow = wmRgba + sy * wmW * 4;
            for (size_t x = 0; x < dstW; x++) {
                size_t sx = (x * wmW) / dstW;
                const uint8_t *s = sRow + sx * 4;
                uint32_t a = s[3];
                if (a == 0) continue;
                uint8_t *d = dRow + x * 4;
                uint32_t inv = 255 - a;
                d[0] = (uint8_t)((s[2] * a + d[0] * inv + 127) / 255);
                d[1] = (uint8_t)((s[1] * a + d[1] * inv + 127) / 255);
                d[2] = (uint8_t)((s[0] * a + d[2] * inv + 127) / 255);
                d[3] = 255;
            }
        }
    }
}

static void composite_camera_circle_pip_bgra(
    uint8_t *dstBase,
    size_t dstW,
    size_t dstH,
    size_t dstStride,
    CVPixelBufferRef camBuf,
    double normCx,
    double normCy,
    double diamRatio
) {
    if (!camBuf) return;
    CVPixelBufferLockBaseAddress(camBuf, kCVPixelBufferLock_ReadOnly);
    size_t camW = CVPixelBufferGetWidth(camBuf);
    size_t camH = CVPixelBufferGetHeight(camBuf);
    size_t camStride = CVPixelBufferGetBytesPerRow(camBuf);
    const uint8_t *camBase = (const uint8_t *)CVPixelBufferGetBaseAddress(camBuf);

    if (camBase && camW > 0 && camH > 0) {
        size_t minSide = MIN(dstW, dstH);
        double ratio = MAX(0.10, MIN(0.65, diamRatio));
        size_t diam = (size_t)MAX(64.0, MIN((double)minSide * 0.72, round((double)minSide * ratio)));
        if (diam + 8 < dstW && diam + 8 < dstH) {
            double radius = (double)diam * 0.5;
            double cx = MAX(radius + 4.0, MIN((double)dstW - radius - 4.0, normCx * (double)dstW));
            double cy = MAX(radius + 4.0, MIN((double)dstH - radius - 4.0, normCy * (double)dstH));
            double innerR = radius - 3.0;
            double outerR = radius + 1.2;

            size_t cropSide = MIN(camW, camH);
            size_t cropX0 = (camW - cropSide) / 2;
            size_t cropY0 = (camH - cropSide) / 2;

            int32_t yStart = MAX(0, (int32_t)floor(cy - outerR));
            int32_t yEnd = MIN((int32_t)dstH - 1, (int32_t)ceil(cy + outerR));
            int32_t xStart = MAX(0, (int32_t)floor(cx - outerR));
            int32_t xEnd = MIN((int32_t)dstW - 1, (int32_t)ceil(cx + outerR));

            for (int32_t y = yStart; y <= yEnd; y++) {
                double dy = (double)y + 0.5 - cy;
                uint8_t *dRow = dstBase + (size_t)y * dstStride;
                for (int32_t x = xStart; x <= xEnd; x++) {
                    double dx = (double)x + 0.5 - cx;
                    double dist = sqrt(dx * dx + dy * dy);
                    if (dist > outerR) continue;

                    uint8_t *d = dRow + (size_t)x * 4;
                    if (dist >= innerR) {
                        // Crisp white ring border with smooth outer anti-aliasing
                        double alpha = 1.0;
                        if (dist > radius) {
                            alpha = MAX(0.0, MIN(1.0, (outerR - dist) / (outerR - radius)));
                        }
                        uint32_t a = (uint32_t)round(alpha * 245.0);
                        uint32_t inv = 255 - a;
                        d[0] = (uint8_t)((255 * a + d[0] * inv + 127) / 255);
                        d[1] = (uint8_t)((255 * a + d[1] * inv + 127) / 255);
                        d[2] = (uint8_t)((255 * a + d[2] * inv + 127) / 255);
                        d[3] = 255;
                    } else {
                        // Horizontal mirror (natural FaceTime-like self-view) + center-square crop
                        double u = 1.0 - ((dx + innerR) / (2.0 * innerR));
                        double v = (dy + innerR) / (2.0 * innerR);
                        size_t sx = cropX0 + (size_t)MAX(0.0, MIN((double)(cropSide - 1), u * (double)(cropSide - 1)));
                        size_t sy = cropY0 + (size_t)MAX(0.0, MIN((double)(cropSide - 1), v * (double)(cropSide - 1)));
                        const uint8_t *s = camBase + sy * camStride + sx * 4;
                        d[0] = s[0];
                        d[1] = s[1];
                        d[2] = s[2];
                        d[3] = 255;
                    }
                }
            }
        }
    }
    CVPixelBufferUnlockBaseAddress(camBuf, kCVPixelBufferLock_ReadOnly);
}

@implementation NullShotMp4Recorder

- (void)dealloc {
    if (self.redactions) {
        free(self.redactions);
        self.redactions = NULL;
    }
    if (self.watermarkRgba) {
        free(self.watermarkRgba);
        self.watermarkRgba = NULL;
    }
    if (self.latestCamPixelBuffer) {
        CVPixelBufferRelease(self.latestCamPixelBuffer);
        self.latestCamPixelBuffer = NULL;
    }
}

- (void)captureOutput:(AVCaptureOutput *)output
didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
       fromConnection:(AVCaptureConnection *)connection {
    (void)output;
    (void)connection;
    if (!self.recording) return;
    CVImageBufferRef pb = CMSampleBufferGetImageBuffer(sampleBuffer);
    if (!pb) return;
    CVPixelBufferRetain(pb);
    [self.camLock lock];
    if (self.latestCamPixelBuffer) {
        CVPixelBufferRelease(self.latestCamPixelBuffer);
    }
    self.latestCamPixelBuffer = pb;
    [self.camLock unlock];
}

- (void)stream:(SCStream *)stream
didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
        ofType:(SCStreamOutputType)type {
    (void)stream;
    if (!self.recording || !CMSampleBufferIsValid(sampleBuffer)) return;

    CMTime pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer);
    if (!CMTIME_IS_VALID(pts)) return;

    if (self.paused) {
        if (!self.hasPauseStart) {
            self.pauseStartPts = pts;
            self.hasPauseStart = YES;
        }
        return;
    }

    if (self.hasPauseStart) {
        CMTime delta = CMTimeSubtract(pts, self.pauseStartPts);
        if (CMTIME_IS_VALID(delta) && CMTimeCompare(delta, kCMTimeZero) > 0) {
            self.pausedOffset = CMTimeAdd(self.pausedOffset, delta);
        }
        self.hasPauseStart = NO;
    }

    CMTime adjustedPts = CMTimeSubtract(pts, self.pausedOffset);

    if (type == SCStreamOutputTypeScreen) {
        CVImageBufferRef imgBuf = CMSampleBufferGetImageBuffer(sampleBuffer);
        if (!imgBuf) return;

        if (!self.sessionStarted) {
            if (self.writer.status == AVAssetWriterStatusUnknown) {
                [self.writer startWriting];
                [self.writer startSessionAtSourceTime:adjustedPts];
                self.firstPts = adjustedPts;
                self.sessionStarted = YES;
            }
        }
        if (!self.sessionStarted || self.writer.status != AVAssetWriterStatusWriting) return;
        if (!self.videoInput.isReadyForMoreMediaData) return;

        if ((self.redactionCount > 0 || self.watermarkRgba != NULL || self.hasCamera || self.showKeystrokes) && self.pixelAdaptor.pixelBufferPool) {
            CVPixelBufferRef dstBuf = NULL;
            if (CVPixelBufferPoolCreatePixelBuffer(kCFAllocatorDefault, self.pixelAdaptor.pixelBufferPool, &dstBuf) == kCVReturnSuccess && dstBuf) {
                CVPixelBufferLockBaseAddress(imgBuf, kCVPixelBufferLock_ReadOnly);
                CVPixelBufferLockBaseAddress(dstBuf, 0);

                size_t srcW = CVPixelBufferGetWidth(imgBuf);
                size_t srcH = CVPixelBufferGetHeight(imgBuf);
                size_t dstW = CVPixelBufferGetWidth(dstBuf);
                size_t dstH = CVPixelBufferGetHeight(dstBuf);
                size_t copyH = MIN(srcH, dstH);
                size_t copyRowBytes = MIN(srcW, dstW) * 4;
                size_t srcStride = CVPixelBufferGetBytesPerRow(imgBuf);
                size_t dstStride = CVPixelBufferGetBytesPerRow(dstBuf);
                uint8_t *srcBase = (uint8_t *)CVPixelBufferGetBaseAddress(imgBuf);
                uint8_t *dstBase = (uint8_t *)CVPixelBufferGetBaseAddress(dstBuf);

                for (size_t y = 0; y < copyH; y++) {
                    memcpy(dstBase + y * dstStride, srcBase + y * srcStride, copyRowBytes);
                }
                if (self.redactionCount > 0) {
                    burn_live_redactions_bgra(dstBase, dstW, dstH, dstStride, self.redactions, self.redactionCount);
                }
                if (self.watermarkRgba != NULL) {
                    blend_watermark_rgba_onto_bgra(dstBase, dstW, dstH, dstStride, self.watermarkRgba, self.watermarkW, self.watermarkH);
                }
                if (self.hasCamera) {
                    CVPixelBufferRef camSnap = NULL;
                    double pCx = 0.86, pCy = 0.82, pRatio = 0.24;
                    [self.camLock lock];
                    if (self.latestCamPixelBuffer) {
                        camSnap = CVPixelBufferRetain(self.latestCamPixelBuffer);
                    }
                    pCx = self.camPipNormCx;
                    pCy = self.camPipNormCy;
                    pRatio = self.camPipDiamRatio;
                    [self.camLock unlock];
                    if (camSnap) {
                        composite_camera_circle_pip_bgra(dstBase, dstW, dstH, dstStride, camSnap, pCx, pCy, pRatio);
                        CVPixelBufferRelease(camSnap);
                    }
                }
                if (self.showKeystrokes) {
                    composite_keystroke_pill_bgra(dstBase, dstW, dstH, dstStride);
                }

                CVPixelBufferUnlockBaseAddress(dstBuf, 0);
                CVPixelBufferUnlockBaseAddress(imgBuf, kCVPixelBufferLock_ReadOnly);

                if ([self.pixelAdaptor appendPixelBuffer:dstBuf withPresentationTime:adjustedPts]) {
                    self.framesWritten += 1;
                }
                CVPixelBufferRelease(dstBuf);
            }
        } else {
            if ([self.pixelAdaptor appendPixelBuffer:imgBuf withPresentationTime:adjustedPts]) {
                self.framesWritten += 1;
            }
        }
    } else if (type == SCStreamOutputTypeAudio && self.audioInput && self.sessionStarted) {
        if (self.writer.status == AVAssetWriterStatusWriting
            && self.audioInput.isReadyForMoreMediaData
            && CMSampleBufferDataIsReady(sampleBuffer)
            && CMTIME_COMPARE_INLINE(pts, >=, self.firstPts)) {
            @try {
                [self.audioInput appendSampleBuffer:sampleBuffer];
            } @catch (NSException *ex) {
                NSLog(@"[NullShot] System audio append skipped: %@", ex);
            }
        }
    } else {
        if (@available(macOS 15.0, *)) {
            if (type == SCStreamOutputTypeMicrophone && self.micInput && self.sessionStarted) {
                if (self.writer.status == AVAssetWriterStatusWriting
                    && self.micInput.isReadyForMoreMediaData
                    && CMSampleBufferDataIsReady(sampleBuffer)
                    && CMTIME_COMPARE_INLINE(pts, >=, self.firstPts)) {
                    @try {
                        [self.micInput appendSampleBuffer:sampleBuffer];
                    } @catch (NSException *ex) {
                        NSLog(@"[NullShot] Mic audio append skipped: %@", ex);
                    }
                }
            }
        }
    }
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    (void)stream;
    if (error) {
        NSLog(@"[NullShot] SCStream stopped with error: %@", error);
    }
    self.recording = NO;
}

@end

// Interactive circular Camera PiP preview panel:
// - Drag anywhere inside recording region to reposition (synced live to MP4 compositor!)
// - Scroll wheel OR hover +/- buttons to resize live in real time!
@interface NullShotCamPipPanel : NSPanel <NSWindowDelegate>
@property (nonatomic, weak) id<NullShotCamPipTarget> recorder;
@property (nonatomic, strong) CALayer *previewLayer;
@property (nonatomic, strong) NSView *controlsBar;
@property (nonatomic, assign) CGRect recGlobalCG; // top-left CG coordinates of recorded region
@property (nonatomic, assign) CGFloat primaryHeight;
- (void)syncToRecorder;
- (void)adjustDiameterBy:(CGFloat)delta;
@end

@interface NullShotCamPipView : NSView
@property (nonatomic, weak) NullShotCamPipPanel *ownerPanel;
@end

@implementation NullShotCamPipView
- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    for (NSTrackingArea *ta in self.trackingAreas) {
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
    self.ownerPanel.controlsBar.hidden = NO;
}
- (void)mouseExited:(NSEvent *)event {
    (void)event;
    self.ownerPanel.controlsBar.hidden = YES;
}
- (void)scrollWheel:(NSEvent *)event {
    CGFloat dy = event.scrollingDeltaY;
    if (fabs(dy) < 0.1) return;
    CGFloat step = event.hasPreciseScrollingDeltas ? (dy * 0.65) : (dy * 6.0);
    [self.ownerPanel adjustDiameterBy:step];
}
@end

@implementation NullShotCamPipPanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }

- (void)layoutCircleViews {
    CGFloat d = self.frame.size.width;
    self.contentView.layer.cornerRadius = d * 0.5;
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    self.previewLayer.frame = self.contentView.bounds;
    [CATransaction commit];
    if (self.controlsBar) {
        CGFloat bw = 56.0, bh = 22.0;
        self.controlsBar.frame = NSMakeRect((d - bw) * 0.5, 8.0, bw, bh);
    }
}

- (void)syncToRecorder {
    id<NullShotCamPipTarget> rec = self.recorder;
    if (!rec) return;
    NSRect f = self.frame;
    CGFloat d = f.size.width;
    CGFloat cgCenterX = NSMidX(f);
    CGFloat cgCenterY = self.primaryHeight - NSMidY(f);
    double normCx = (cgCenterX - self.recGlobalCG.origin.x) / MAX(1.0, self.recGlobalCG.size.width);
    double normCy = (cgCenterY - self.recGlobalCG.origin.y) / MAX(1.0, self.recGlobalCG.size.height);
    double minLogical = MAX(1.0, MIN(self.recGlobalCG.size.width, self.recGlobalCG.size.height));
    double ratio = (double)d / minLogical;

    [rec.camLock lock];
    rec.camPipNormCx = MAX(0.05, MIN(0.95, normCx));
    rec.camPipNormCy = MAX(0.05, MIN(0.95, normCy));
    rec.camPipDiamRatio = MAX(0.10, MIN(0.65, ratio));
    [rec.camLock unlock];
}

- (void)adjustDiameterBy:(CGFloat)delta {
    NSRect f = self.frame;
    CGFloat minSide = MIN(self.recGlobalCG.size.width, self.recGlobalCG.size.height);
    CGFloat minD = MAX(56.0, minSide * 0.12);
    CGFloat maxD = MIN(340.0, minSide * 0.62);
    CGFloat newD = MAX(minD, MIN(maxD, round(f.size.width + delta)));
    if (fabs(newD - f.size.width) < 0.5) return;
    CGFloat cx = NSMidX(f);
    CGFloat cy = NSMidY(f);
    NSRect nf = NSMakeRect(round(cx - newD * 0.5), round(cy - newD * 0.5), newD, newD);
    [self setFrame:nf display:YES];
    [self layoutCircleViews];
    [self syncToRecorder];
}

- (void)onZoomOut:(id)sender {
    (void)sender;
    [self adjustDiameterBy:-20.0];
}

- (void)onZoomIn:(id)sender {
    (void)sender;
    [self adjustDiameterBy:20.0];
}

- (void)windowDidMove:(NSNotification *)notification {
    (void)notification;
    [self syncToRecorder];
}
@end

static NullShotMp4Recorder *gRecorder = nil;

char *ns_start_mp4_recording(
    uint32_t display_id,
    float x,
    float y,
    float w,
    float h,
    uint32_t fps,
    bool capture_audio,
    bool capture_mic,
    const char *mic_device_id,
    bool capture_camera,
    const char *camera_device_id,
    float camera_pip_scale,
    bool show_cursor,
    bool show_mouse_clicks,
    bool show_keystrokes,
    const char *output_path,
    const NsLiveRedaction *redactions,
    size_t redaction_count,
    const uint8_t *watermark_rgba,
    uint32_t watermark_w,
    uint32_t watermark_h
) {
    @autoreleasepool {
        if (gRecorder && gRecorder.recording) {
            return strdup("A recording session is already in progress");
        }
        if (!output_path) return strdup("Output path is null");

        NSString *pathStr = [NSString stringWithUTF8String:output_path];
        NSString *micIdStr = (mic_device_id && strlen(mic_device_id) > 0)
            ? [NSString stringWithUTF8String:mic_device_id]
            : nil;
        NSString *camIdStr = (camera_device_id && strlen(camera_device_id) > 0)
            ? [NSString stringWithUTF8String:camera_device_id]
            : nil;
        NSURL *outURL = [NSURL fileURLWithPath:pathStr];
        [[NSFileManager defaultManager] removeItemAtURL:outURL error:nil];

        // Never block the main thread on TCC dialogs! Only activate mic/camera tracks once authorized;
        // if NotDetermined, trigger non-blocking macOS prompt so the next recording has it immediately.
        BOOL micAuthorized = NO;
        if (capture_mic) {
            AVAuthorizationStatus mst = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
            if (mst == AVAuthorizationStatusAuthorized) {
                micAuthorized = YES;
            } else if (mst == AVAuthorizationStatusNotDetermined) {
                ns_request_mic_permission();
            }
        }
        BOOL camAuthorized = NO;
        if (capture_camera) {
            AVAuthorizationStatus cst = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
            if (cst == AVAuthorizationStatusAuthorized) {
                camAuthorized = YES;
            } else if (cst == AVAuthorizationStatusNotDetermined) {
                ns_request_camera_permission();
            }
        }

        __block char *errOut = NULL;
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);

        [SCShareableContent getShareableContentExcludingDesktopWindows:NO
                                                   onScreenWindowsOnly:YES
                                                     completionHandler:^(SCShareableContent *content, NSError *err) {
            if (err || !content) {
                errOut = ns_dup_nsstring(err ? err.localizedDescription : @"SCShareableContent unavailable");
                dispatch_semaphore_signal(sem);
                return;
            }

            SCDisplay *target = nil;
            for (SCDisplay *d in content.displays) {
                if (d.displayID == display_id) {
                    target = d;
                    break;
                }
            }
            if (!target) target = content.displays.firstObject;
            if (!target) {
                errOut = strdup("No display found");
                dispatch_semaphore_signal(sem);
                return;
            }

            pid_t myPid = getpid();
            NSMutableArray<SCRunningApplication *> *excluded = [NSMutableArray array];
            for (SCRunningApplication *app in content.applications) {
                if (app.processID == myPid) [excluded addObject:app];
            }

            SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:target
                                                         excludingApplications:excluded
                                                              exceptingWindows:@[]];

            float scale = scale_for_display(target.displayID);
            // Clamp sourceRect strictly inside display bounds so SCStream never rejects with -3812
            double dispW = (double)target.width;
            double dispH = (double)target.height;
            double rx = MAX(0.0, MIN((double)x, dispW - 16.0));
            double ry = MAX(0.0, MIN((double)y, dispH - 16.0));
            double rw = MAX(16.0, MIN((double)w, dispW - rx));
            double rh = MAX(16.0, MIN((double)h, dispH - ry));

            // H.264 requires even dimensions
            size_t outW = ((size_t)MAX(16.0, round(rw * scale))) & ~(size_t)1;
            size_t outH = ((size_t)MAX(16.0, round(rh * scale))) & ~(size_t)1;
            uint32_t clampedFps = fps > 0 ? MIN(fps, 60) : 30;

            SCStreamConfiguration *cfg = [[SCStreamConfiguration alloc] init];
            cfg.sourceRect = CGRectMake(rx, ry, rw, rh);
            cfg.width = outW;
            cfg.height = outH;
            cfg.minimumFrameInterval = CMTimeMake(1, (int32_t)clampedFps);
            cfg.pixelFormat = kCVPixelFormatType_32BGRA;
            cfg.showsCursor = show_cursor ? YES : NO;
            cfg.queueDepth = 5;
            cfg.capturesAudio = capture_audio ? YES : NO;
            if (@available(macOS 15.0, *)) {
                cfg.showMouseClicks = show_mouse_clicks ? YES : NO;
                if (micAuthorized) {
                    cfg.captureMicrophone = YES;
                    if (micIdStr) {
                        cfg.microphoneCaptureDeviceID = micIdStr;
                    }
                }
            }

            NSError *writerErr = nil;
            AVAssetWriter *writer = [[AVAssetWriter alloc] initWithURL:outURL fileType:AVFileTypeMPEG4 error:&writerErr];
            if (writerErr || !writer) {
                errOut = ns_dup_nsstring(writerErr ? writerErr.localizedDescription : @"AVAssetWriter init failed");
                dispatch_semaphore_signal(sem);
                return;
            }

            NSDictionary *videoSettings = @{
                AVVideoCodecKey: AVVideoCodecTypeH264,
                AVVideoWidthKey: @(outW),
                AVVideoHeightKey: @(outH),
                AVVideoCompressionPropertiesKey: @{
                    AVVideoAverageBitRateKey: @(MAX((size_t)2500000, outW * outH * 4)),
                    AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
                },
            };
            AVAssetWriterInput *vInput = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo
                                                                            outputSettings:videoSettings];
            vInput.expectsMediaDataInRealTime = YES;

            NSDictionary *pbAttrs = @{
                (id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
                (id)kCVPixelBufferWidthKey: @(outW),
                (id)kCVPixelBufferHeightKey: @(outH),
            };
            AVAssetWriterInputPixelBufferAdaptor *adaptor =
                [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:vInput
                                                                                 sourcePixelBufferAttributes:pbAttrs];

            if ([writer canAddInput:vInput]) {
                [writer addInput:vInput];
            }

            AVAssetWriterInput *aInput = nil;
            if (capture_audio) {
                NSDictionary *audioSettings = @{
                    AVFormatIDKey: @(kAudioFormatMPEG4AAC),
                    AVNumberOfChannelsKey: @(2),
                    AVSampleRateKey: @(48000),
                    AVEncoderBitRateKey: @(128000),
                };
                aInput = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:audioSettings];
                aInput.expectsMediaDataInRealTime = YES;
                if ([writer canAddInput:aInput]) {
                    [writer addInput:aInput];
                }
            }

            AVAssetWriterInput *mInput = nil;
            if (micAuthorized) {
                if (@available(macOS 15.0, *)) {
                    NSDictionary *micSettings = @{
                        AVFormatIDKey: @(kAudioFormatMPEG4AAC),
                        AVNumberOfChannelsKey: @(2),
                        AVSampleRateKey: @(48000),
                        AVEncoderBitRateKey: @(128000),
                    };
                    mInput = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:micSettings];
                    mInput.expectsMediaDataInRealTime = YES;
                    if ([writer canAddInput:mInput]) {
                        [writer addInput:mInput];
                    }
                }
            }

            NullShotMp4Recorder *rec = [[NullShotMp4Recorder alloc] init];
            rec.writer = writer;
            rec.videoInput = vInput;
            rec.pixelAdaptor = adaptor;
            rec.audioInput = aInput;
            rec.micInput = mInput;
            rec.outputPath = pathStr;
            rec.sampleQueue = dispatch_queue_create("com.nullshot.recorder.samples", DISPATCH_QUEUE_SERIAL);
            rec.pausedOffset = kCMTimeZero;
            rec.outWidth = outW;
            rec.outHeight = outH;
            rec.camLock = [[NSLock alloc] init];
            rec.showKeystrokes = show_keystrokes ? YES : NO;
            if (show_keystrokes) {
                ns_keystroke_hud_start();
            }

            if (camAuthorized) {
                AVCaptureDevice *camDev = camIdStr
                    ? [AVCaptureDevice deviceWithUniqueID:camIdStr]
                    : [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
                if (!camDev) {
                    camDev = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
                }
                if (camDev) {
                    NSError *camErr = nil;
                    AVCaptureDeviceInput *camIn = [AVCaptureDeviceInput deviceInputWithDevice:camDev error:&camErr];
                    if (camIn && !camErr) {
                        AVCaptureSession *cs = [[AVCaptureSession alloc] init];
                        if ([cs canSetSessionPreset:AVCaptureSessionPreset640x480]) {
                            cs.sessionPreset = AVCaptureSessionPreset640x480;
                        }
                        if ([cs canAddInput:camIn]) {
                            [cs addInput:camIn];
                        }
                        AVCaptureVideoDataOutput *vOut = [[AVCaptureVideoDataOutput alloc] init];
                        vOut.videoSettings = @{(id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA)};
                        vOut.alwaysDiscardsLateVideoFrames = YES;
                        rec.camQueue = dispatch_queue_create("com.nullshot.recorder.camera", DISPATCH_QUEUE_SERIAL);
                        [vOut setSampleBufferDelegate:rec queue:rec.camQueue];
                        if ([cs canAddOutput:vOut]) {
                            [cs addOutput:vOut];
                        }
                        rec.camSession = cs;
                        rec.hasCamera = YES;
                        // Start camera asynchronously on camQueue so it NEVER deadlocks with the main thread!
                        dispatch_async(rec.camQueue, ^{
                            [cs startRunning];
                        });

                        // Initialize live Camera PiP geometry from user's chosen scale
                        CGRect dispBounds = CGDisplayBounds(target.displayID);
                        CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
                        CGFloat minLogical = MIN((CGFloat)rw, (CGFloat)rh);
                        double initRatio = (camera_pip_scale > 0.08f && camera_pip_scale < 0.70f)
                            ? (double)camera_pip_scale
                            : 0.24;
                        CGFloat pipDiam = MAX(56.0, MIN(340.0, round(minLogical * initRatio)));
                        if (pipDiam + 12.0 >= rw || pipDiam + 12.0 >= rh) {
                            pipDiam = MAX(48.0, minLogical * 0.45);
                        }
                        CGFloat margin = MAX(10.0, round(minLogical * 0.03));
                        CGFloat localCx = (CGFloat)rw - margin - pipDiam * 0.5;
                        CGFloat localCy = (CGFloat)rh - margin - pipDiam * 0.5;
                        rec.camPipNormCx = MAX(0.05, MIN(0.95, localCx / MAX(1.0, (CGFloat)rw)));
                        rec.camPipNormCy = MAX(0.05, MIN(0.95, localCy / MAX(1.0, (CGFloat)rh)));
                        rec.camPipDiamRatio = (double)pipDiam / MAX(1.0, (double)minLogical);

                        // Interactive live circular PiP preview panel (draggable + scroll/hover +/- resizable, excluded from SCK!)
                        CGRect recGlobalCG = CGRectMake(dispBounds.origin.x + rx, dispBounds.origin.y + ry, rw, rh);
                        CGFloat gx = recGlobalCG.origin.x + localCx - pipDiam * 0.5;
                        CGFloat gy = recGlobalCG.origin.y + localCy - pipDiam * 0.5;
                        CGFloat appkitY = primaryH - (gy + pipDiam);
                        dispatch_async(dispatch_get_main_queue(), ^{
                            NullShotCamPipPanel *pip = [[NullShotCamPipPanel alloc]
                                initWithContentRect:NSMakeRect(gx, appkitY, pipDiam, pipDiam)
                                          styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                                            backing:NSBackingStoreBuffered
                                              defer:NO];
                            pip.recorder = rec;
                            pip.recGlobalCG = recGlobalCG;
                            pip.primaryHeight = primaryH;
                            pip.delegate = pip;
                            pip.opaque = NO;
                            pip.backgroundColor = [NSColor clearColor];
                            pip.hasShadow = YES;
                            pip.ignoresMouseEvents = NO;
                            pip.movableByWindowBackground = YES;
                            pip.floatingPanel = YES;
                            pip.becomesKeyOnlyIfNeeded = YES;
                            pip.hidesOnDeactivate = NO;
                            pip.canHide = NO;
                            pip.level = (NSWindowLevel)CGShieldingWindowLevel();
                            pip.collectionBehavior =
                                NSWindowCollectionBehaviorCanJoinAllSpaces |
                                NSWindowCollectionBehaviorFullScreenAuxiliary |
                                NSWindowCollectionBehaviorStationary |
                                NSWindowCollectionBehaviorIgnoresCycle;

                            NullShotCamPipView *cv = [[NullShotCamPipView alloc] initWithFrame:NSMakeRect(0, 0, pipDiam, pipDiam)];
                            cv.ownerPanel = pip;
                            cv.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
                            cv.wantsLayer = YES;
                            cv.layer.cornerRadius = pipDiam * 0.5;
                            cv.layer.masksToBounds = YES;
                            cv.layer.borderWidth = 2.2;
                            cv.layer.borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.92].CGColor;

                            AVCaptureVideoPreviewLayer *pl = [AVCaptureVideoPreviewLayer layerWithSession:cs];
                            pl.frame = cv.bounds;
                            pl.videoGravity = AVLayerVideoGravityResizeAspectFill;
                            pl.transform = CATransform3DMakeScale(-1.0, 1.0, 1.0); // mirrored self-view
                            [cv.layer addSublayer:pl];
                            pip.previewLayer = pl;

                            // Hover-only compact [-][+] resize pill at bottom of circle
                            CGFloat bw = 56.0, bh = 22.0;
                            NSView *bar = [[NSView alloc] initWithFrame:NSMakeRect((pipDiam - bw) * 0.5, 8.0, bw, bh)];
                            bar.wantsLayer = YES;
                            bar.layer.cornerRadius = 11.0;
                            bar.layer.backgroundColor = [NSColor colorWithCalibratedWhite:0.08 alpha:0.78].CGColor;
                            bar.layer.borderWidth = 0.7;
                            bar.layer.borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.25].CGColor;
                            bar.hidden = YES;

                            NSButton *minusBtn = [[NSButton alloc] initWithFrame:NSMakeRect(2, 0, 26, bh)];
                            minusBtn.bordered = NO;
                            minusBtn.attributedTitle = [[NSAttributedString alloc]
                                initWithString:@"−"
                                    attributes:@{
                                        NSFontAttributeName: [NSFont systemFontOfSize:14.0 weight:NSFontWeightBold],
                                        NSForegroundColorAttributeName: [NSColor whiteColor],
                                    }];
                            minusBtn.target = pip;
                            minusBtn.action = @selector(onZoomOut:);
                            [bar addSubview:minusBtn];

                            NSButton *plusBtn = [[NSButton alloc] initWithFrame:NSMakeRect(28, 0, 26, bh)];
                            plusBtn.bordered = NO;
                            plusBtn.attributedTitle = [[NSAttributedString alloc]
                                initWithString:@"+"
                                    attributes:@{
                                        NSFontAttributeName: [NSFont systemFontOfSize:14.0 weight:NSFontWeightBold],
                                        NSForegroundColorAttributeName: [NSColor whiteColor],
                                    }];
                            plusBtn.target = pip;
                            plusBtn.action = @selector(onZoomIn:);
                            [bar addSubview:plusBtn];

                            [cv addSubview:bar];
                            pip.controlsBar = bar;

                            pip.contentView = cv;
                            [pip orderFrontRegardless];
                            rec.camPreviewPanel = pip;
                        });
                    }
                }
            }

            if (redactions && redaction_count > 0) {
                rec.redactions = (NsLiveRedaction *)calloc(redaction_count, sizeof(NsLiveRedaction));
                memcpy(rec.redactions, redactions, redaction_count * sizeof(NsLiveRedaction));
                rec.redactionCount = redaction_count;
            }
            if (watermark_rgba && watermark_w > 0 && watermark_h > 0) {
                size_t wmBytes = (size_t)watermark_w * (size_t)watermark_h * 4;
                rec.watermarkRgba = (uint8_t *)malloc(wmBytes);
                if (rec.watermarkRgba) {
                    memcpy(rec.watermarkRgba, watermark_rgba, wmBytes);
                    rec.watermarkW = watermark_w;
                    rec.watermarkH = watermark_h;
                }
            }

            SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:cfg delegate:rec];
            NSError *addErr = nil;
            [stream addStreamOutput:rec type:SCStreamOutputTypeScreen sampleHandlerQueue:rec.sampleQueue error:&addErr];
            if (addErr) {
                errOut = ns_dup_nsstring(addErr.localizedDescription);
                dispatch_semaphore_signal(sem);
                return;
            }
            if (capture_audio) {
                [stream addStreamOutput:rec type:SCStreamOutputTypeAudio sampleHandlerQueue:rec.sampleQueue error:nil];
            }
            if (micAuthorized && mInput) {
                if (@available(macOS 15.0, *)) {
                    [stream addStreamOutput:rec type:SCStreamOutputTypeMicrophone sampleHandlerQueue:rec.sampleQueue error:nil];
                }
            }

            rec.stream = stream;
            rec.recording = YES;
            rec.startMonotonicMs = now_monotonic_ms();
            gRecorder = rec;

            [stream startCaptureWithCompletionHandler:^(NSError *startErr) {
                if (startErr) {
                    NSLog(@"[NullShot] startCapture failed: %@", startErr);
                    rec.recording = NO;
                    gRecorder = nil;
                    if (rec.camSession) {
                        [rec.camSession stopRunning];
                        rec.camSession = nil;
                    }
                    if (rec.camPreviewPanel) {
                        NSPanel *pip = rec.camPreviewPanel;
                        rec.camPreviewPanel = nil;
                        dispatch_async(dispatch_get_main_queue(), ^{ [pip orderOut:nil]; });
                    }
                    [[NSFileManager defaultManager] removeItemAtURL:outURL error:nil];
                    errOut = ns_dup_nsstring(startErr.localizedDescription);
                }
                dispatch_semaphore_signal(sem);
            }];
        }];

        if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(8 * NSEC_PER_SEC))) != 0) {
            if (gRecorder) {
                gRecorder.recording = NO;
                if (gRecorder.camSession) { [gRecorder.camSession stopRunning]; }
                gRecorder = nil;
            }
            return strdup("Timed out starting ScreenCaptureKit stream");
        }
        return errOut;
    }
}

bool ns_pause_mp4_recording(void) {
    if (!gRecorder || !gRecorder.recording || gRecorder.paused) return false;
    gRecorder.paused = YES;
    gRecorder.pauseEnteredMs = now_monotonic_ms();
    return true;
}

bool ns_resume_mp4_recording(void) {
    if (!gRecorder || !gRecorder.recording || !gRecorder.paused) return false;
    gRecorder.pausedAccumMs += (now_monotonic_ms() - gRecorder.pauseEnteredMs);
    gRecorder.paused = NO;
    return true;
}

char *ns_stop_mp4_recording(void) {
    @autoreleasepool {
        if (!gRecorder) return NULL;
        NullShotMp4Recorder *rec = gRecorder;
        gRecorder = nil;
        rec.recording = NO;
        if (rec.showKeystrokes) {
            ns_keystroke_hud_stop();
        }

        if (rec.camSession) {
            [rec.camSession stopRunning];
            rec.camSession = nil;
        }
        if (rec.camPreviewPanel) {
            NSPanel *pip = rec.camPreviewPanel;
            rec.camPreviewPanel = nil;
            dispatch_async(dispatch_get_main_queue(), ^{
                [pip orderOut:nil];
            });
        }

        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        [rec.stream stopCaptureWithCompletionHandler:^(NSError *stopErr) {
            (void)stopErr;
            dispatch_async(rec.sampleQueue, ^{
                if (rec.sessionStarted && rec.writer.status == AVAssetWriterStatusWriting) {
                    [rec.videoInput markAsFinished];
                    if (rec.audioInput) [rec.audioInput markAsFinished];
                    if (rec.micInput) [rec.micInput markAsFinished];
                    [rec.writer finishWritingWithCompletionHandler:^{
                        dispatch_semaphore_signal(sem);
                    }];
                } else {
                    [rec.writer cancelWriting];
                    dispatch_semaphore_signal(sem);
                }
            });
        }];

        dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(10 * NSEC_PER_SEC)));
        return ns_dup_nsstring(rec.outputPath);
    }
}

NsRecordingStatus ns_mp4_recording_status(void) {
    NsRecordingStatus st = {0};
    if (!gRecorder) return st;
    st.is_recording = gRecorder.recording;
    st.is_paused = gRecorder.paused;
    st.frames_written = gRecorder.framesWritten;
    uint64_t now = now_monotonic_ms();
    uint64_t pausedNow = gRecorder.paused ? (now - gRecorder.pauseEnteredMs) : 0;
    uint64_t totalPaused = gRecorder.pausedAccumMs + pausedNow;
    st.elapsed_ms = now > (gRecorder.startMonotonicMs + totalPaused)
        ? (now - gRecorder.startMonotonicMs - totalPaused)
        : 0;
    return st;
}

// ---------------------------------------------------------------------------
// Hardware-Timed ScreenCaptureKit GIF Recorder (smooth 15 FPS, GPU-scaled <= 840px, real frame pacing)
// ---------------------------------------------------------------------------

@interface NullShotGifRecorder : NSObject <SCStreamOutput, SCStreamDelegate, AVCaptureVideoDataOutputSampleBufferDelegate, NullShotCamPipTarget>
@property (nonatomic, strong) SCStream *stream;
@property (nonatomic, strong) dispatch_queue_t sampleQueue;
@property (nonatomic, strong) AVCaptureSession *camSession;
@property (nonatomic, strong) dispatch_queue_t camQueue;
@property (nonatomic, strong) NSLock *camLock;
@property (nonatomic, assign) CVPixelBufferRef latestCamPixelBuffer;
@property (nonatomic, assign) BOOL hasCamera;
@property (nonatomic, assign) BOOL showKeystrokes;
@property (nonatomic, strong) NSPanel *camPreviewPanel;
@property (nonatomic, assign) double camPipNormCx;
@property (nonatomic, assign) double camPipNormCy;
@property (nonatomic, assign) double camPipDiamRatio;
@property (nonatomic, assign) BOOL recording;
@property (nonatomic, assign) BOOL paused;
@property (nonatomic, assign) uint64_t startMonotonicMs;
@property (nonatomic, assign) uint64_t pausedAccumMs;
@property (nonatomic, assign) uint64_t pauseEnteredMs;
@property (nonatomic, assign) uint64_t lastFrameMs;
@property (nonatomic, assign) uint32_t targetFps;
@property (nonatomic, assign) NsLiveRedaction *redactions;
@property (nonatomic, assign) size_t redactionCount;
@property (nonatomic, assign) double redactionScale;
@property (nonatomic, assign) uint8_t *watermarkRgba;
@property (nonatomic, assign) size_t watermarkW;
@property (nonatomic, assign) size_t watermarkH;
@property (nonatomic, assign) NsGifFrame *frames;
@property (nonatomic, assign) size_t frameCount;
@property (nonatomic, assign) size_t frameCap;
@end

@implementation NullShotGifRecorder

- (void)dealloc {
    if (self.redactions) { free(self.redactions); self.redactions = NULL; }
    if (self.watermarkRgba) { free(self.watermarkRgba); self.watermarkRgba = NULL; }
    if (self.latestCamPixelBuffer) { CVPixelBufferRelease(self.latestCamPixelBuffer); self.latestCamPixelBuffer = NULL; }
    if (self.frames) {
        for (size_t i = 0; i < self.frameCount; i++) {
            if (self.frames[i].rgba) free(self.frames[i].rgba);
        }
        free(self.frames);
        self.frames = NULL;
    }
}

- (void)captureOutput:(AVCaptureOutput *)output
didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
       fromConnection:(AVCaptureConnection *)connection {
    (void)output;
    (void)connection;
    if (!self.recording) return;
    CVImageBufferRef pb = CMSampleBufferGetImageBuffer(sampleBuffer);
    if (!pb) return;
    CVPixelBufferRetain(pb);
    [self.camLock lock];
    if (self.latestCamPixelBuffer) {
        CVPixelBufferRelease(self.latestCamPixelBuffer);
    }
    self.latestCamPixelBuffer = pb;
    [self.camLock unlock];
}

- (void)stream:(SCStream *)stream
didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
        ofType:(SCStreamOutputType)type {
    (void)stream;
    if (type != SCStreamOutputTypeScreen || !self.recording || self.paused) return;
    if (!CMSampleBufferIsValid(sampleBuffer) || self.frameCount >= self.frameCap) return;

    CVImageBufferRef imgBuf = CMSampleBufferGetImageBuffer(sampleBuffer);
    if (!imgBuf) return;

    uint64_t now = now_monotonic_ms();
    uint64_t minGapMs = (uint64_t)(1000 / MAX(1u, self.targetFps));
    if (self.lastFrameMs > 0 && now > self.lastFrameMs && (now - self.lastFrameMs) + 4 < minGapMs) {
        return;
    }

    CVPixelBufferLockBaseAddress(imgBuf, kCVPixelBufferLock_ReadOnly);
    size_t w = CVPixelBufferGetWidth(imgBuf);
    size_t h = CVPixelBufferGetHeight(imgBuf);
    size_t srcStride = CVPixelBufferGetBytesPerRow(imgBuf);
    const uint8_t *srcBase = (const uint8_t *)CVPixelBufferGetBaseAddress(imgBuf);

    if (srcBase && w > 0 && h > 0) {
        size_t byteCount = w * h * 4;
        uint8_t *bgraTmp = (uint8_t *)malloc(byteCount);
        if (bgraTmp) {
            for (size_t y = 0; y < h; y++) {
                memcpy(bgraTmp + y * w * 4, srcBase + y * srcStride, w * 4);
            }
            if (self.redactionCount > 0) {
                burn_live_redactions_bgra(bgraTmp, w, h, w * 4, self.redactions, self.redactionCount);
            }
            if (self.watermarkRgba != NULL) {
                blend_watermark_rgba_onto_bgra(bgraTmp, w, h, w * 4, self.watermarkRgba, self.watermarkW, self.watermarkH);
            }
            if (self.hasCamera) {
                CVPixelBufferRef camSnap = NULL;
                double pCx = 0.86, pCy = 0.82, pRatio = 0.24;
                [self.camLock lock];
                if (self.latestCamPixelBuffer) {
                    camSnap = CVPixelBufferRetain(self.latestCamPixelBuffer);
                }
                pCx = self.camPipNormCx;
                pCy = self.camPipNormCy;
                pRatio = self.camPipDiamRatio;
                [self.camLock unlock];
                if (camSnap) {
                    composite_camera_circle_pip_bgra(bgraTmp, w, h, w * 4, camSnap, pCx, pCy, pRatio);
                    CVPixelBufferRelease(camSnap);
                }
            }
            if (self.showKeystrokes) {
                composite_keystroke_pill_bgra(bgraTmp, w, h, w * 4);
            }
            // In-place BGRA -> RGBA swap
            for (size_t i = 0; i < byteCount; i += 4) {
                uint8_t b = bgraTmp[i];
                bgraTmp[i] = bgraTmp[i + 2];
                bgraTmp[i + 2] = b;
                bgraTmp[i + 3] = 255;
            }

            // Record exact real elapsed delay onto the previous frame so playback speed is 100% real-time!
            uint16_t defaultCs = (uint16_t)MAX(4u, 100u / MAX(1u, self.targetFps));
            if (self.frameCount > 0 && self.lastFrameMs > 0 && now > self.lastFrameMs) {
                uint64_t deltaCs = (now - self.lastFrameMs + 5) / 10;
                self.frames[self.frameCount - 1].delay_cs = (uint16_t)MAX((uint64_t)3, MIN((uint64_t)120, deltaCs));
            }
            self.frames[self.frameCount].rgba = bgraTmp;
            self.frames[self.frameCount].width = (uint32_t)w;
            self.frames[self.frameCount].height = (uint32_t)h;
            self.frames[self.frameCount].delay_cs = defaultCs;
            self.frameCount += 1;
            self.lastFrameMs = now;
        }
    }
    CVPixelBufferUnlockBaseAddress(imgBuf, kCVPixelBufferLock_ReadOnly);
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    (void)stream;
    (void)error;
    self.recording = NO;
}
@end

static NullShotGifRecorder *gGifRecorder = nil;

char *ns_start_gif_recording(
    uint32_t display_id,
    float x,
    float y,
    float w,
    float h,
    uint32_t fps,
    bool capture_camera,
    const char *camera_device_id,
    float camera_pip_scale,
    bool show_cursor,
    bool show_mouse_clicks,
    bool show_keystrokes,
    const NsLiveRedaction *redactions,
    size_t redaction_count,
    const uint8_t *watermark_rgba,
    uint32_t watermark_w,
    uint32_t watermark_h
) {
    @autoreleasepool {
        if (gGifRecorder && gGifRecorder.recording) {
            return strdup("A GIF recording session is already in progress");
        }
        NSString *camIdStr = (camera_device_id && strlen(camera_device_id) > 0)
            ? [NSString stringWithUTF8String:camera_device_id]
            : nil;
        BOOL camAuthorized = NO;
        if (capture_camera) {
            AVAuthorizationStatus cst = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
            if (cst == AVAuthorizationStatusAuthorized) {
                camAuthorized = YES;
            } else if (cst == AVAuthorizationStatusNotDetermined) {
                ns_request_camera_permission();
            }
        }
        __block char *errOut = NULL;
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);

        [SCShareableContent getShareableContentExcludingDesktopWindows:NO
                                                   onScreenWindowsOnly:YES
                                                     completionHandler:^(SCShareableContent *content, NSError *err) {
            if (err || !content) {
                errOut = ns_dup_nsstring(err ? err.localizedDescription : @"SCShareableContent unavailable");
                dispatch_semaphore_signal(sem);
                return;
            }
            SCDisplay *target = nil;
            for (SCDisplay *d in content.displays) {
                if (d.displayID == display_id) { target = d; break; }
            }
            if (!target) target = content.displays.firstObject;
            if (!target) {
                errOut = strdup("No display found");
                dispatch_semaphore_signal(sem);
                return;
            }

            pid_t myPid = getpid();
            NSMutableArray<SCRunningApplication *> *excluded = [NSMutableArray array];
            for (SCRunningApplication *app in content.applications) {
                if (app.processID == myPid) [excluded addObject:app];
            }
            SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:target
                                                         excludingApplications:excluded
                                                              exceptingWindows:@[]];

            double dispW = (double)target.width;
            double dispH = (double)target.height;
            double rx = MAX(0.0, MIN((double)x, dispW - 16.0));
            double ry = MAX(0.0, MIN((double)y, dispH - 16.0));
            double rw = MAX(16.0, MIN((double)w, dispW - rx));
            double rh = MAX(16.0, MIN((double)h, dispH - ry));

            float dispScale = scale_for_display(target.displayID);
            double fullW = rw * dispScale;
            double fullH = rh * dispScale;
            // Hardware GPU downscale directly to <= 840px wide for silky 15 FPS + fast encoding + small GIF!
            double gifRatio = (fullW > 840.0) ? (840.0 / fullW) : 1.0;
            size_t outW = (size_t)MAX(16.0, round(fullW * gifRatio));
            size_t outH = (size_t)MAX(16.0, round(fullH * gifRatio));
            uint32_t clampedFps = (fps > 0) ? MIN(15u, MAX(6u, fps)) : 15u;

            SCStreamConfiguration *cfg = [[SCStreamConfiguration alloc] init];
            cfg.sourceRect = CGRectMake(rx, ry, rw, rh);
            cfg.width = outW;
            cfg.height = outH;
            cfg.scalesToFit = YES;
            cfg.minimumFrameInterval = CMTimeMake(1, (int32_t)clampedFps);
            cfg.pixelFormat = kCVPixelFormatType_32BGRA;
            cfg.showsCursor = show_cursor ? YES : NO;
            cfg.queueDepth = 5;
            if (@available(macOS 15.0, *)) {
                cfg.showMouseClicks = show_mouse_clicks ? YES : NO;
            }

            NullShotGifRecorder *rec = [[NullShotGifRecorder alloc] init];
            rec.sampleQueue = dispatch_queue_create("com.nullshot.gif.samples", DISPATCH_QUEUE_SERIAL);
            rec.camLock = [[NSLock alloc] init];
            rec.showKeystrokes = show_keystrokes ? YES : NO;
            if (show_keystrokes) {
                ns_keystroke_hud_start();
            }
            rec.targetFps = clampedFps;
            rec.frameCap = 360; // Up to 24s @ 15fps
            rec.frames = (NsGifFrame *)calloc(rec.frameCap, sizeof(NsGifFrame));

            if (camAuthorized) {
                AVCaptureDevice *camDev = camIdStr
                    ? [AVCaptureDevice deviceWithUniqueID:camIdStr]
                    : [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
                if (!camDev) camDev = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
                if (camDev) {
                    NSError *camErr = nil;
                    AVCaptureDeviceInput *camIn = [AVCaptureDeviceInput deviceInputWithDevice:camDev error:&camErr];
                    if (camIn && !camErr) {
                        AVCaptureSession *cs = [[AVCaptureSession alloc] init];
                        if ([cs canSetSessionPreset:AVCaptureSessionPreset640x480]) {
                            cs.sessionPreset = AVCaptureSessionPreset640x480;
                        }
                        if ([cs canAddInput:camIn]) [cs addInput:camIn];
                        AVCaptureVideoDataOutput *vOut = [[AVCaptureVideoDataOutput alloc] init];
                        vOut.videoSettings = @{(id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA)};
                        vOut.alwaysDiscardsLateVideoFrames = YES;
                        rec.camQueue = dispatch_queue_create("com.nullshot.gif.camera", DISPATCH_QUEUE_SERIAL);
                        [vOut setSampleBufferDelegate:rec queue:rec.camQueue];
                        if ([cs canAddOutput:vOut]) [cs addOutput:vOut];
                        rec.camSession = cs;
                        rec.hasCamera = YES;
                        dispatch_async(rec.camQueue, ^{ [cs startRunning]; });

                        CGRect dispBounds = CGDisplayBounds(target.displayID);
                        CGFloat primaryH = CGDisplayBounds(CGMainDisplayID()).size.height;
                        CGFloat minLogical = MIN((CGFloat)rw, (CGFloat)rh);
                        double initRatio = (camera_pip_scale > 0.08f && camera_pip_scale < 0.70f)
                            ? (double)camera_pip_scale : 0.24;
                        CGFloat pipDiam = MAX(56.0, MIN(340.0, round(minLogical * initRatio)));
                        if (pipDiam + 12.0 >= rw || pipDiam + 12.0 >= rh) {
                            pipDiam = MAX(48.0, minLogical * 0.45);
                        }
                        CGFloat margin = MAX(10.0, round(minLogical * 0.03));
                        CGFloat localCx = (CGFloat)rw - margin - pipDiam * 0.5;
                        CGFloat localCy = (CGFloat)rh - margin - pipDiam * 0.5;
                        rec.camPipNormCx = MAX(0.05, MIN(0.95, localCx / MAX(1.0, (CGFloat)rw)));
                        rec.camPipNormCy = MAX(0.05, MIN(0.95, localCy / MAX(1.0, (CGFloat)rh)));
                        rec.camPipDiamRatio = (double)pipDiam / MAX(1.0, (double)minLogical);

                        CGRect recGlobalCG = CGRectMake(dispBounds.origin.x + rx, dispBounds.origin.y + ry, rw, rh);
                        CGFloat gx = recGlobalCG.origin.x + localCx - pipDiam * 0.5;
                        CGFloat gy = recGlobalCG.origin.y + localCy - pipDiam * 0.5;
                        CGFloat appkitY = primaryH - (gy + pipDiam);
                        dispatch_async(dispatch_get_main_queue(), ^{
                            NullShotCamPipPanel *pip = [[NullShotCamPipPanel alloc]
                                initWithContentRect:NSMakeRect(gx, appkitY, pipDiam, pipDiam)
                                          styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                                            backing:NSBackingStoreBuffered
                                              defer:NO];
                            pip.recorder = rec;
                            pip.recGlobalCG = recGlobalCG;
                            pip.primaryHeight = primaryH;
                            pip.delegate = pip;
                            pip.opaque = NO;
                            pip.backgroundColor = [NSColor clearColor];
                            pip.hasShadow = YES;
                            pip.ignoresMouseEvents = NO;
                            pip.movableByWindowBackground = YES;
                            pip.floatingPanel = YES;
                            pip.becomesKeyOnlyIfNeeded = YES;
                            pip.hidesOnDeactivate = NO;
                            pip.canHide = NO;
                            pip.level = (NSWindowLevel)CGShieldingWindowLevel();
                            pip.collectionBehavior =
                                NSWindowCollectionBehaviorCanJoinAllSpaces |
                                NSWindowCollectionBehaviorFullScreenAuxiliary |
                                NSWindowCollectionBehaviorStationary |
                                NSWindowCollectionBehaviorIgnoresCycle;

                            NullShotCamPipView *cv = [[NullShotCamPipView alloc] initWithFrame:NSMakeRect(0, 0, pipDiam, pipDiam)];
                            cv.ownerPanel = pip;
                            cv.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
                            cv.wantsLayer = YES;
                            cv.layer.cornerRadius = pipDiam * 0.5;
                            cv.layer.masksToBounds = YES;
                            cv.layer.borderWidth = 2.2;
                            cv.layer.borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.92].CGColor;

                            AVCaptureVideoPreviewLayer *pl = [AVCaptureVideoPreviewLayer layerWithSession:cs];
                            pl.frame = cv.bounds;
                            pl.videoGravity = AVLayerVideoGravityResizeAspectFill;
                            pl.transform = CATransform3DMakeScale(-1.0, 1.0, 1.0);
                            [cv.layer addSublayer:pl];
                            pip.previewLayer = pl;

                            CGFloat bw = 56.0, bh = 22.0;
                            NSView *bar = [[NSView alloc] initWithFrame:NSMakeRect((pipDiam - bw) * 0.5, 8.0, bw, bh)];
                            bar.wantsLayer = YES;
                            bar.layer.cornerRadius = 11.0;
                            bar.layer.backgroundColor = [NSColor colorWithCalibratedWhite:0.08 alpha:0.78].CGColor;
                            bar.layer.borderWidth = 0.7;
                            bar.layer.borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.25].CGColor;
                            bar.hidden = YES;

                            NSButton *minusBtn = [[NSButton alloc] initWithFrame:NSMakeRect(2, 0, 26, bh)];
                            minusBtn.bordered = NO;
                            minusBtn.attributedTitle = [[NSAttributedString alloc]
                                initWithString:@"−"
                                    attributes:@{
                                        NSFontAttributeName: [NSFont systemFontOfSize:14.0 weight:NSFontWeightBold],
                                        NSForegroundColorAttributeName: [NSColor whiteColor],
                                    }];
                            minusBtn.target = pip;
                            minusBtn.action = @selector(onZoomOut:);
                            [bar addSubview:minusBtn];

                            NSButton *plusBtn = [[NSButton alloc] initWithFrame:NSMakeRect(28, 0, 26, bh)];
                            plusBtn.bordered = NO;
                            plusBtn.attributedTitle = [[NSAttributedString alloc]
                                initWithString:@"+"
                                    attributes:@{
                                        NSFontAttributeName: [NSFont systemFontOfSize:14.0 weight:NSFontWeightBold],
                                        NSForegroundColorAttributeName: [NSColor whiteColor],
                                    }];
                            plusBtn.target = pip;
                            plusBtn.action = @selector(onZoomIn:);
                            [bar addSubview:plusBtn];

                            [cv addSubview:bar];
                            pip.controlsBar = bar;
                            pip.contentView = cv;
                            [pip orderFrontRegardless];
                            rec.camPreviewPanel = pip;
                        });
                    }
                }
            }

            if (redactions && redaction_count > 0) {
                rec.redactions = (NsLiveRedaction *)calloc(redaction_count, sizeof(NsLiveRedaction));
                for (size_t i = 0; i < redaction_count; i++) {
                    NsLiveRedaction r = redactions[i];
                    r.x = (int32_t)round(r.x * gifRatio);
                    r.y = (int32_t)round(r.y * gifRatio);
                    r.width = (uint32_t)MAX(1.0, round(r.width * gifRatio));
                    r.height = (uint32_t)MAX(1.0, round(r.height * gifRatio));
                    rec.redactions[i] = r;
                }
                rec.redactionCount = redaction_count;
            }
            if (watermark_rgba && watermark_w > 0 && watermark_h > 0) {
                size_t wmBytes = (size_t)watermark_w * (size_t)watermark_h * 4;
                rec.watermarkRgba = (uint8_t *)malloc(wmBytes);
                if (rec.watermarkRgba) {
                    memcpy(rec.watermarkRgba, watermark_rgba, wmBytes);
                    rec.watermarkW = watermark_w;
                    rec.watermarkH = watermark_h;
                }
            }

            SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:cfg delegate:rec];
            NSError *addErr = nil;
            [stream addStreamOutput:rec type:SCStreamOutputTypeScreen sampleHandlerQueue:rec.sampleQueue error:&addErr];
            if (addErr) {
                errOut = ns_dup_nsstring(addErr.localizedDescription);
                dispatch_semaphore_signal(sem);
                return;
            }

            rec.stream = stream;
            rec.recording = YES;
            rec.startMonotonicMs = now_monotonic_ms();
            gGifRecorder = rec;

            [stream startCaptureWithCompletionHandler:^(NSError *startErr) {
                if (startErr) {
                    rec.recording = NO;
                    gGifRecorder = nil;
                    errOut = ns_dup_nsstring(startErr.localizedDescription);
                }
                dispatch_semaphore_signal(sem);
            }];
        }];

        if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(8 * NSEC_PER_SEC))) != 0) {
            if (gGifRecorder) { gGifRecorder.recording = NO; gGifRecorder = nil; }
            return strdup("Timed out starting GIF ScreenCaptureKit stream");
        }
        return errOut;
    }
}

bool ns_pause_gif_recording(void) {
    if (!gGifRecorder || !gGifRecorder.recording || gGifRecorder.paused) return false;
    gGifRecorder.paused = YES;
    gGifRecorder.pauseEnteredMs = now_monotonic_ms();
    return true;
}

bool ns_resume_gif_recording(void) {
    if (!gGifRecorder || !gGifRecorder.recording || !gGifRecorder.paused) return false;
    gGifRecorder.pausedAccumMs += (now_monotonic_ms() - gGifRecorder.pauseEnteredMs);
    gGifRecorder.paused = NO;
    gGifRecorder.lastFrameMs = now_monotonic_ms();
    return true;
}

NsGifCaptureResult ns_stop_gif_recording(void) {
    @autoreleasepool {
        NsGifCaptureResult out = {0};
        if (!gGifRecorder) {
            out.error = strdup("No active GIF recording");
            return out;
        }
        NullShotGifRecorder *rec = gGifRecorder;
        gGifRecorder = nil;
        rec.recording = NO;
        if (rec.showKeystrokes) {
            ns_keystroke_hud_stop();
        }
        if (rec.camSession) {
            [rec.camSession stopRunning];
            rec.camSession = nil;
        }
        if (rec.camPreviewPanel) {
            NSPanel *pip = rec.camPreviewPanel;
            rec.camPreviewPanel = nil;
            dispatch_async(dispatch_get_main_queue(), ^{
                [pip orderOut:nil];
            });
        }

        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        [rec.stream stopCaptureWithCompletionHandler:^(NSError *stopErr) {
            (void)stopErr;
            dispatch_async(rec.sampleQueue, ^{
                dispatch_semaphore_signal(sem);
            });
        }];
        dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(5 * NSEC_PER_SEC)));

        // Transfer ownership of frames array to caller
        out.frames = rec.frames;
        out.count = rec.frameCount;
        rec.frames = NULL;
        rec.frameCount = 0;
        return out;
    }
}

void ns_free_gif_capture_result(NsGifCaptureResult res) {
    if (res.frames) {
        for (size_t i = 0; i < res.count; i++) {
            if (res.frames[i].rgba) free(res.frames[i].rgba);
        }
        free(res.frames);
    }
    if (res.error) free(res.error);
}

NsRecordingStatus ns_gif_recording_status(void) {
    NsRecordingStatus st = {0};
    if (!gGifRecorder) return st;
    st.is_recording = gGifRecorder.recording;
    st.is_paused = gGifRecorder.paused;
    st.frames_written = gGifRecorder.frameCount;
    uint64_t now = now_monotonic_ms();
    uint64_t pausedNow = gGifRecorder.paused ? (now - gGifRecorder.pauseEnteredMs) : 0;
    uint64_t totalPaused = gGifRecorder.pausedAccumMs + pausedNow;
    st.elapsed_ms = now > (gGifRecorder.startMonotonicMs + totalPaused)
        ? (now - gGifRecorder.startMonotonicMs - totalPaused)
        : 0;
    return st;
}

void ns_enhance_overlay_windows_for_display(uint32_t display_id) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *captureWin = nil;
        NSWindow *hudWin = nil;
        NSWindow *frameWin = nil;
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
            }
        }
        // Order recording frame first, then HUD strictly on top without stealing focus from target app!
        if (frameWin && frameWin.isVisible) {
            [frameWin orderFrontRegardless];
        }
        if (hudWin && hudWin.isVisible) {
            [hudWin orderFrontRegardless];
        }
        if (captureWin) {
            [NSApp activateIgnoringOtherApps:YES];
            [captureWin makeKeyAndOrderFront:nil];
        }
    });
}

void ns_enhance_overlay_windows(void) {
    ns_enhance_overlay_windows_for_display(0);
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
    if (gRecorder && gRecorder.camPreviewPanel) {
        gRecorder.camPreviewPanel.level = (NSWindowLevel)CGShieldingWindowLevel();
        [gRecorder.camPreviewPanel orderFrontRegardless];
    }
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
@property (nonatomic, strong) NullShotHudButton *btnApplyTrim;
@property (nonatomic, assign) double totalDurationSec;
@property (nonatomic, assign) BOOL trimExpanded;
@end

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
    CGFloat extraH = 74.0;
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

    self.btnApplyTrim.enabled = NO;
    self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
        initWithString:NS_T(@"裁剪中…", @"Trimming…")
            attributes:@{
                NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                NSForegroundColorAttributeName: [NSColor whiteColor],
            }];

    NSString *srcPath = [self.filePath copy];
    NSString *tmpPath = [srcPath stringByAppendingString:@".trim.mp4"];
    [[NSFileManager defaultManager] removeItemAtPath:tmpPath error:nil];

    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:srcPath] options:nil];
    AVAssetExportSession *exporter = [[AVAssetExportSession alloc] initWithAsset:asset
                                                                      presetName:AVAssetExportPresetPassthrough];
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
                self.trimRangeLabel.stringValue = [NSString stringWithFormat:NS_T(@"已无损裁剪为 %.1fs ✓", @"Trimmed losslessly to %.1fs ✓"), newDur];
                NSDictionary *attrs = [fm attributesOfItemAtPath:srcPath error:nil];
                unsigned long long bytes = [attrs fileSize];
                NSString *sizeStr = (bytes >= 1024 * 1024)
                    ? [NSString stringWithFormat:@"%.1f MB", (double)bytes / (1024.0 * 1024.0)]
                    : [NSString stringWithFormat:@"%.0f KB", MAX(1.0, (double)bytes / 1024.0)];
                uint64_t secs = (uint64_t)llround(newDur);
                self.subLabel.stringValue = [NSString stringWithFormat:NS_T(@"%02llu:%02llu · %@ · 已裁剪保存", @"%02llu:%02llu · %@ · Trimmed"), secs / 60, secs % 60, sizeStr];
                self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
                    initWithString:NS_T(@"应用裁剪", @"Apply Trim")
                        attributes:@{
                            NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                            NSForegroundColorAttributeName: [NSColor whiteColor],
                        }];
            } else {
                [[NSFileManager defaultManager] removeItemAtPath:tmpPath error:nil];
                self.trimRangeLabel.stringValue = NS_T(@"裁剪失败（视频过短或格式受限）", @"Trim failed (clip too short or unsupported)");
                self.btnApplyTrim.attributedTitle = [[NSAttributedString alloc]
                    initWithString:NS_T(@"重试裁剪", @"Retry Trim")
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
        }
        CGFloat cardW = isMp4 ? 426.0 : 376.0;
        CGFloat cardH = 108.0;
        CGFloat px = NSMaxX(vf) - cardW - 22.0;
        CGFloat py = NSMinY(vf) + 22.0;

        NullShotRecDoneController *ctrl = [[NullShotRecDoneController alloc] init];
        ctrl.filePath = pathStr;
        ctrl.formatLabel = fmtStr;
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

        if (isMp4) {
            NullShotHudButton *trimBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(bx, 14, 50, 28)];
            bx += 56.0;
            trimBtn.bordered = NO;
            trimBtn.wantsLayer = YES;
            trimBtn.layer.cornerRadius = 7.0;
            trimBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.22 green:0.23 blue:0.27 alpha:1.0].CGColor;
            trimBtn.attributedTitle = [[NSAttributedString alloc]
                initWithString:NS_T(@"裁剪", @"Trim")
                    attributes:@{
                        NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                        NSForegroundColorAttributeName: [NSColor whiteColor],
                    }];
            trimBtn.target = ctrl;
            trimBtn.action = @selector(onToggleTrim:);
            [headerBox addSubview:trimBtn];
        }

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

        // Expandable lossless MP4 trim drawer at bottom (hidden until user clicks 裁剪)
        if (isMp4) {
            NSView *drawer = [[NSView alloc] initWithFrame:NSMakeRect(12, 8, cardW - 24, 66)];
            drawer.autoresizingMask = NSViewWidthSizable | NSViewMaxYMargin;
            drawer.hidden = YES;

            NSTextField *rangeLbl = [NSTextField labelWithString:[NSString stringWithFormat:NS_T(@"保留 0.0s – %.1fs（无损掐头去尾）", @"Keep 0.0s – %.1fs (Lossless Trim)"), totalSec]];
            rangeLbl.frame = NSMakeRect(0, 44, cardW - 110, 16);
            rangeLbl.font = [NSFont monospacedDigitSystemFontOfSize:10.5 weight:NSFontWeightMedium];
            rangeLbl.textColor = [NSColor colorWithCalibratedWhite:0.82 alpha:1.0];
            [drawer addSubview:rangeLbl];
            ctrl.trimRangeLabel = rangeLbl;

            NullShotHudButton *applyBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(cardW - 100, 40, 76, 22)];
            applyBtn.bordered = NO;
            applyBtn.wantsLayer = YES;
            applyBtn.layer.cornerRadius = 6.0;
            applyBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.12 green:0.68 blue:0.42 alpha:1.0].CGColor;
            applyBtn.attributedTitle = [[NSAttributedString alloc]
                initWithString:NS_T(@"应用裁剪", @"Apply Trim")
                    attributes:@{
                        NSFontAttributeName: [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                        NSForegroundColorAttributeName: [NSColor whiteColor],
                    }];
            applyBtn.target = ctrl;
            applyBtn.action = @selector(onApplyTrim:);
            [drawer addSubview:applyBtn];
            ctrl.btnApplyTrim = applyBtn;

            NSTextField *sLbl = [NSTextField labelWithString:NS_T(@"起", @"In")];
            sLbl.frame = NSMakeRect(0, 22, 18, 16);
            sLbl.font = [NSFont systemFontOfSize:10.5];
            sLbl.textColor = [NSColor colorWithCalibratedWhite:0.65 alpha:1.0];
            [drawer addSubview:sLbl];

            NSSlider *sSl = [NSSlider sliderWithValue:0.0 minValue:0.0 maxValue:totalSec target:ctrl action:@selector(onTrimSliderChanged:)];
            sSl.frame = NSMakeRect(20, 20, cardW - 48, 18);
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

    NSColor *green = [NSColor colorWithCalibratedRed:0.12 green:0.78 blue:0.46 alpha:0.95];
    [green setStroke];
    NSBezierPath *outline = [NSBezierPath bezierPathWithRect:r];
    outline.lineWidth = 2.0;
    CGFloat dash[2] = {6.0, 4.0};
    [outline setLineDash:dash count:2 phase:0.0];
    [outline stroke];

    // Corner brackets
    CGFloat arm = MIN(16.0, MIN(r.size.width, r.size.height) * 0.25);
    NSBezierPath *corners = [NSBezierPath bezierPath];
    corners.lineWidth = 3.2;
    [corners moveToPoint:NSMakePoint(NSMinX(r), NSMinY(r) + arm)];
    [corners lineToPoint:NSMakePoint(NSMinX(r), NSMinY(r))];
    [corners lineToPoint:NSMakePoint(NSMinX(r) + arm, NSMinY(r))];

    [corners moveToPoint:NSMakePoint(NSMaxX(r) - arm, NSMinY(r))];
    [corners lineToPoint:NSMakePoint(NSMaxX(r), NSMinY(r))];
    [corners lineToPoint:NSMakePoint(NSMaxX(r), NSMinY(r) + arm)];

    [corners moveToPoint:NSMakePoint(NSMinX(r), NSMaxY(r) - arm)];
    [corners lineToPoint:NSMakePoint(NSMinX(r), NSMaxY(r))];
    [corners lineToPoint:NSMakePoint(NSMinX(r) + arm, NSMaxY(r))];

    [corners moveToPoint:NSMakePoint(NSMaxX(r) - arm, NSMaxY(r))];
    [corners lineToPoint:NSMakePoint(NSMaxX(r), NSMaxY(r))];
    [corners lineToPoint:NSMakePoint(NSMaxX(r), NSMaxY(r) - arm)];
    [corners stroke];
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

        // Interactive non-activating control bar (496x48)
        CGFloat hudW = 496.0, hudH = 48.0;
        CGFloat hudCgX = MAX(16.0, (CGFloat)global_x);
        CGFloat hudCgY = ((CGFloat)global_y >= 104.0)
            ? ((CGFloat)global_y - hudH - 10.0)
            : ((CGFloat)global_y + (CGFloat)logical_h + 10.0);
        if (hudCgY + hudH > primaryH - 12.0) hudCgY = primaryH - hudH - 24.0;
        CGFloat hudAppKitY = primaryH - (hudCgY + hudH);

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

        NSVisualEffectView *bg = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, hudW, hudH)];
        bg.material = NSVisualEffectMaterialHUDWindow;
        bg.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        bg.state = NSVisualEffectStateActive;
        bg.appearance = [NSAppearance appearanceNamed:NSAppearanceNameVibrantDark];
        bg.wantsLayer = YES;
        bg.layer.cornerRadius = 12.0;
        bg.layer.masksToBounds = YES;
        bg.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.09 green:0.10 blue:0.13 alpha:0.90].CGColor;
        bg.layer.borderWidth = 1.0;
        bg.layer.borderColor = [NSColor colorWithCalibratedRed:0.12 green:0.78 blue:0.46 alpha:0.42].CGColor;

        NSView *dot = [[NSView alloc] initWithFrame:NSMakeRect(14, 19, 10, 10)];
        dot.wantsLayer = YES;
        dot.layer.cornerRadius = 5.0;
        dot.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.12 green:0.78 blue:0.46 alpha:1.0].CGColor;
        [bg addSubview:dot];

        NSTextField *titleLbl = [NSTextField labelWithString:NS_T(@"滚动长截图采集中…", @"Scroll Capturing…")];
        titleLbl.frame = NSMakeRect(32, 23, 218, 17);
        titleLbl.font = [NSFont monospacedDigitSystemFontOfSize:12.0 weight:NSFontWeightSemibold];
        titleLbl.textColor = [NSColor whiteColor];
        [bg addSubview:titleLbl];

        NSTextField *subLbl = [NSTextField labelWithString:NS_T(@"向下滚动页面即可实时拼接", @"Scroll down slowly to stitch live")];
        subLbl.frame = NSMakeRect(32, 6, 218, 15);
        subLbl.font = [NSFont systemFontOfSize:10.5];
        subLbl.textColor = [NSColor colorWithCalibratedWhite:0.72 alpha:1.0];
        [bg addSubview:subLbl];

        NullShotScrollHudController *ctrl = [[NullShotScrollHudController alloc] init];
        ctrl.framePanel = framePanel;
        ctrl.hudPanel = hudPanel;
        ctrl.titleLabel = titleLbl;
        ctrl.subLabel = subLbl;
        ctrl.callback = on_action;

        NullShotHudButton *autoBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(260, 10, 82, 28)];
        autoBtn.bordered = NO;
        autoBtn.wantsLayer = YES;
        autoBtn.layer.cornerRadius = 7.0;
        autoBtn.layer.backgroundColor = auto_scroll
            ? [NSColor colorWithCalibratedRed:0.06 green:0.44 blue:0.96 alpha:1.0].CGColor
            : [NSColor colorWithCalibratedRed:0.22 green:0.23 blue:0.27 alpha:1.0].CGColor;
        autoBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:(auto_scroll ? NS_T(@"自动滚:开", @"Auto: On") : NS_T(@"自动滚:关", @"Auto: Off"))
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        autoBtn.target = ctrl;
        autoBtn.action = @selector(onToggleAuto:);
        [bg addSubview:autoBtn];
        ctrl.autoBtn = autoBtn;

        NullShotHudButton *doneBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(348, 10, 70, 28)];
        doneBtn.bordered = NO;
        doneBtn.wantsLayer = YES;
        doneBtn.layer.cornerRadius = 7.0;
        doneBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.10 green:0.72 blue:0.42 alpha:1.0].CGColor;
        doneBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"完成", @"Done")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightSemibold],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
        doneBtn.target = ctrl;
        doneBtn.action = @selector(onFinish:);
        [bg addSubview:doneBtn];

        NullShotHudButton *cancelBtn = [[NullShotHudButton alloc] initWithFrame:NSMakeRect(424, 10, 58, 28)];
        cancelBtn.bordered = NO;
        cancelBtn.wantsLayer = YES;
        cancelBtn.layer.cornerRadius = 7.0;
        cancelBtn.layer.backgroundColor = [NSColor colorWithCalibratedRed:0.24 green:0.24 blue:0.28 alpha:1.0].CGColor;
        cancelBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:NS_T(@"取消", @"Cancel")
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor colorWithCalibratedRed:1.0 green:0.55 blue:0.55 alpha:1.0],
                }];
        cancelBtn.target = ctrl;
        cancelBtn.action = @selector(onCancel:);
        [bg addSubview:cancelBtn];

        hudPanel.contentView = bg;
        gScrollHudCtrl = ctrl;
        [hudPanel orderFrontRegardless];
    });
}

void ns_update_scroll_panels(uint32_t width, uint32_t total_height, uint32_t frames, const char *status, bool auto_scroll) {
    NSString *stStr = status ? [NSString stringWithUTF8String:status] : @"";
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gScrollHudCtrl) return;
        gScrollHudCtrl.titleLabel.stringValue = [NSString stringWithFormat:NS_T(@"%u×%u px · 已拼 %u 段", @"%u×%u px · %u frames"), width, total_height, frames];
        gScrollHudCtrl.subLabel.stringValue = stStr;
        gScrollHudCtrl.autoBtn.layer.backgroundColor = auto_scroll
            ? [NSColor colorWithCalibratedRed:0.06 green:0.44 blue:0.96 alpha:1.0].CGColor
            : [NSColor colorWithCalibratedRed:0.22 green:0.23 blue:0.27 alpha:1.0].CGColor;
        gScrollHudCtrl.autoBtn.attributedTitle = [[NSAttributedString alloc]
            initWithString:(auto_scroll ? NS_T(@"自动滚:开", @"Auto: On") : NS_T(@"自动滚:关", @"Auto: Off"))
                attributes:@{
                    NSFontAttributeName: [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
                    NSForegroundColorAttributeName: [NSColor whiteColor],
                }];
    });
}

void ns_hide_scroll_panels(void) {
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
