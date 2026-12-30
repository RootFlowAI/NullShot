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

// ---------------------------------------------------------------------------
// Hardware-accelerated ScreenCaptureKit + VideoToolbox MP4 Recorder with Live Redaction
// ---------------------------------------------------------------------------

@interface NullShotMp4Recorder : NSObject <SCStreamOutput, SCStreamDelegate>
@property (nonatomic, strong) SCStream *stream;
@property (nonatomic, strong) AVAssetWriter *writer;
@property (nonatomic, strong) AVAssetWriterInput *videoInput;
@property (nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor *pixelAdaptor;
@property (nonatomic, strong) AVAssetWriterInput *audioInput;
@property (nonatomic, strong) dispatch_queue_t sampleQueue;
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
    if (!wmRgba || wmW == 0 || wmH == 0) return;
    size_t h = MIN(dstH, wmH);
    size_t w = MIN(dstW, wmW);
    for (size_t y = 0; y < h; y++) {
        uint8_t *dRow = dstBase + y * dstStride;
        const uint8_t *sRow = wmRgba + y * wmW * 4;
        for (size_t x = 0; x < w; x++) {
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

        if ((self.redactionCount > 0 || self.watermarkRgba != NULL) && self.pixelAdaptor.pixelBufferPool) {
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
        if (self.writer.status == AVAssetWriterStatusWriting && self.audioInput.isReadyForMoreMediaData) {
            [self.audioInput appendSampleBuffer:sampleBuffer];
        }
    }
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    (void)stream;
    (void)error;
    self.recording = NO;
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
        NSURL *outURL = [NSURL fileURLWithPath:pathStr];
        [[NSFileManager defaultManager] removeItemAtURL:outURL error:nil];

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
            // H.264 requires even dimensions
            size_t outW = ((size_t)MAX(16.0, round(w * scale))) & ~(size_t)1;
            size_t outH = ((size_t)MAX(16.0, round(h * scale))) & ~(size_t)1;
            uint32_t clampedFps = fps > 0 ? MIN(fps, 60) : 30;

            SCStreamConfiguration *cfg = [[SCStreamConfiguration alloc] init];
            cfg.sourceRect = CGRectMake(x, y, w, h);
            cfg.width = outW;
            cfg.height = outH;
            cfg.minimumFrameInterval = CMTimeMake(1, (int32_t)clampedFps);
            cfg.pixelFormat = kCVPixelFormatType_32BGRA;
            cfg.showsCursor = YES;
            cfg.queueDepth = 5;
            cfg.capturesAudio = capture_audio ? YES : NO;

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

            NullShotMp4Recorder *rec = [[NullShotMp4Recorder alloc] init];
            rec.writer = writer;
            rec.videoInput = vInput;
            rec.pixelAdaptor = adaptor;
            rec.audioInput = aInput;
            rec.outputPath = pathStr;
            rec.sampleQueue = dispatch_queue_create("com.nullshot.recorder.samples", DISPATCH_QUEUE_SERIAL);
            rec.pausedOffset = kCMTimeZero;
            rec.outWidth = outW;
            rec.outHeight = outH;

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

            rec.stream = stream;
            rec.recording = YES;
            rec.startMonotonicMs = now_monotonic_ms();
            gRecorder = rec;

            [stream startCaptureWithCompletionHandler:^(NSError *startErr) {
                if (startErr) {
                    rec.recording = NO;
                    gRecorder = nil;
                    errOut = ns_dup_nsstring(startErr.localizedDescription);
                }
                dispatch_semaphore_signal(sem);
            }];
        }];

        dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(8 * NSEC_PER_SEC)));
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

        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        [rec.stream stopCaptureWithCompletionHandler:^(NSError *stopErr) {
            (void)stopErr;
            dispatch_async(rec.sampleQueue, ^{
                if (rec.sessionStarted && rec.writer.status == AVAssetWriterStatusWriting) {
                    [rec.videoInput markAsFinished];
                    if (rec.audioInput) [rec.audioInput markAsFinished];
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

void ns_enhance_overlay_windows(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        BOOL hasCaptureOverlay = NO;
        NSWindow *hudWin = nil;
        NSWindow *frameWin = nil;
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
                    hasCaptureOverlay = YES;
                    win.ignoresMouseEvents = NO;
                    // Place above macOS menu bar & Dock so (0, 0) matches display (0, 0) with 0px offset!
                    win.level = NSScreenSaverWindowLevel;
                    NSScreen *scr = win.screen ?: [NSScreen screens].firstObject;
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
                    win.ignoresMouseEvents = NO;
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
        if (hasCaptureOverlay) {
            [NSApp activateIgnoringOtherApps:YES];
        }
    });
}

void ns_activate_app(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [NSApp activateIgnoringOtherApps:YES];
    });
}

void ns_show_main_window(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [NSApp activateIgnoringOtherApps:YES];
        for (NSWindow *win in [NSApp windows]) {
            if ((win.styleMask & NSWindowStyleMaskTitled) != 0) {
                [win deminiaturize:nil];
                [win makeKeyAndOrderFront:nil];
            }
        }
    });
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
