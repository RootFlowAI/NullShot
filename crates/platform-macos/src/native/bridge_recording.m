#import "bridge_internal.h"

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


void ns_raise_active_cam_preview_panel(void) {
    if (gRecorder && gRecorder.camPreviewPanel) {
        gRecorder.camPreviewPanel.level = (NSWindowLevel)CGShieldingWindowLevel();
        [gRecorder.camPreviewPanel orderFrontRegardless];
    }
    if (gGifRecorder && gGifRecorder.camPreviewPanel) {
        gGifRecorder.camPreviewPanel.level = (NSWindowLevel)CGShieldingWindowLevel();
        [gGifRecorder.camPreviewPanel orderFrontRegardless];
    }
}
