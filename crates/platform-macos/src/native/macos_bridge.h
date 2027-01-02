#ifndef NULLSHOT_MACOS_BRIDGE_H
#define NULLSHOT_MACOS_BRIDGE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct {
    uint8_t *data;
    size_t len;
    uint32_t width;
    uint32_t height;
    float scale_factor;
    char *error;
} NsImageBuffer;

typedef struct {
    int32_t x;
    int32_t y;
    uint32_t width;
    uint32_t height;
    uint8_t r;
    uint8_t g;
    uint8_t b;
    uint8_t a;
    bool fake_mosaic;
} NsLiveRedaction;

typedef struct {
    bool is_recording;
    bool is_paused;
    uint64_t elapsed_ms;
    uint64_t frames_written;
} NsRecordingStatus;

void ns_free_string(char *ptr);
void ns_free_image_buffer(NsImageBuffer buf);

bool ns_check_screen_permission(void);
bool ns_request_screen_permission(void);
bool ns_check_accessibility_permission(void);
void ns_request_accessibility_permission(void);
bool ns_check_mic_permission(void);
bool ns_check_camera_permission(void);

char *ns_list_displays_json(void);
uint32_t ns_cursor_display_id(void);
char *ns_list_windows_json(void);
char *ns_list_microphones_json(void);
char *ns_list_cameras_json(void);
void ns_request_mic_permission(void);
void ns_request_camera_permission(void);

NsImageBuffer ns_capture_display(uint32_t display_id);
NsImageBuffer ns_capture_region(uint32_t display_id, float x, float y, float w, float h);

bool ns_element_rect_at(float x, float y, float *out_x, float *out_y, float *out_w, float *out_h);
char *ns_element_hierarchy_at_json(int32_t owner_pid, float x, float y);

char *ns_recognize_text_json(const uint8_t *rgba, uint32_t width, uint32_t height);
char *ns_recognize_text_fast_json(const uint8_t *rgba, uint32_t width, uint32_t height);
char *ns_detect_barcodes_json(const uint8_t *rgba, uint32_t width, uint32_t height);

bool ns_copy_png_to_clipboard(const uint8_t *png_bytes, size_t len);
NsImageBuffer ns_read_image_from_clipboard(void);
bool ns_copy_text_to_clipboard(const char *utf8_text);
bool ns_copy_file_to_clipboard(const char *file_path);

bool ns_inject_scroll(float logical_x, float logical_y, int32_t delta_lines);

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
);
bool ns_pause_mp4_recording(void);
bool ns_resume_mp4_recording(void);
char *ns_stop_mp4_recording(void);
NsRecordingStatus ns_mp4_recording_status(void);

typedef struct {
    uint8_t *rgba;
    uint32_t width;
    uint32_t height;
    uint16_t delay_cs;
} NsGifFrame;

typedef struct {
    NsGifFrame *frames;
    size_t count;
    char *error;
} NsGifCaptureResult;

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
);
bool ns_pause_gif_recording(void);
bool ns_resume_gif_recording(void);
NsGifCaptureResult ns_stop_gif_recording(void);
void ns_free_gif_capture_result(NsGifCaptureResult res);
NsRecordingStatus ns_gif_recording_status(void);

void ns_enhance_overlay_windows(void);
void ns_enhance_overlay_windows_for_display(uint32_t display_id);
void ns_activate_app(void);
void ns_save_previous_front_app(void);
void ns_restore_previous_front_app(void);
void ns_show_main_window(void);
void ns_set_dock_icon_visible(bool visible);
bool ns_is_launch_at_login(void);
bool ns_set_launch_at_login(bool enabled);
bool ns_activate_existing_instance(void);
void ns_set_pin_window_click_through(const char *title, bool click_through);
void ns_set_pin_window_click_through_rect(
    const char *title,
    bool click_through,
    float bar_x,
    float bar_y,
    float bar_w,
    float bar_h
);
uint8_t ns_pin_window_pointer_state(const char *title);
bool ns_start_file_drag(const char *file_path);
void ns_register_reopen_callback(void (*cb)(void));

typedef void (*NsScrollHudActionCb)(uint8_t action); // 1 = toggle auto, 2 = finish & copy, 3 = cancel, 4 = finish & edit, 5 = finish & save
void ns_show_scroll_panels(
    float global_x,
    float global_y,
    float logical_w,
    float logical_h,
    bool auto_scroll,
    NsScrollHudActionCb on_action
);
void ns_update_scroll_panels(uint32_t width, uint32_t total_height, uint32_t frames, const char *status, bool auto_scroll);
void ns_hide_scroll_panels(void);

void ns_show_countdown_overlay(
    float global_x,
    float global_y,
    float logical_w,
    float logical_h,
    uint8_t seconds_left,
    const char *label
);
void ns_hide_countdown_overlay(void);

typedef void (*NsRecordHudActionCb)(uint8_t action); // 1 = toggle pause, 2 = stop
void ns_show_recording_panels(
    float global_x,
    float global_y,
    float logical_w,
    float logical_h,
    const char *format_label,
    uint32_t live_redaction_count,
    bool has_watermark,
    NsRecordHudActionCb on_action
);
void ns_update_recording_panels(uint64_t elapsed_ms, uint64_t frames_written, bool is_paused);
void ns_hide_recording_panels(void);
void ns_show_recording_done_panel(const char *file_path, const char *format_label, uint64_t elapsed_ms);
void ns_set_ui_language(bool is_english);
void ns_set_ui_appearance(uint8_t mode); // 0 = system, 1 = light, 2 = dark
typedef void (*NsPickFileCb)(const char *path);
void ns_pick_image_file_above_overlay(const char *title, NsPickFileCb on_done);

#endif
