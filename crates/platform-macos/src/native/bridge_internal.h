#pragma once

#import "macos_bridge.h"

#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreServices/CoreServices.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <ServiceManagement/ServiceManagement.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <Vision/Vision.h>
#import <Security/SecRandom.h>

// Shared internal helpers across native Objective-C modules
char *ns_dup_nsstring(NSString *str);
char *ns_json_from_object(id obj);
float scale_for_display(uint32_t display_id);
void ns_raise_active_cam_preview_panel(void);

// Shared live scroll-capture region & HUD exclusion bounds (defined in bridge_capture_ocr.m)
extern volatile BOOL gScrollNeedInitialWarp;
extern volatile BOOL gScrollHudActive;
extern NSRect gScrollHudFrameCG;
extern NSRect gScrollRegionCG;
