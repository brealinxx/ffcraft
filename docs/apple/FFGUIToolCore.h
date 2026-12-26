/*
 * FFGUIToolCore.h — C ABI Bridge Contract for Apple (macOS / iOS / iPadOS) Native Shells
 *
 * Maps 1:1 to `ffguitool_core::platform_bridge::PlatformEngineHandle` (BRIDGE_API_VERSION = 1).
 * When adding an Xcode / XCFramework target (`crates/apple-ffi` with crate-type = ["staticlib"]),
 * export these 8 `extern "C"` symbols delegating directly to `PlatformEngineHandle`.
 *
 * Memory ownership:
 *   - Every non-NULL `char*` returned by `ffgui_engine_dispatch_json` must be freed via `ffgui_string_free`.
 *   - Every non-NULL `FFGUIPreviewPair*` returned by `ffgui_engine_render_preview_pair` must be freed via
 *     `ffgui_preview_pair_free`.
 *   - Event callback payloads (`event_json`) are borrowed for the duration of the callback; copy if retaining.
 */

#ifndef FFGUITOOL_CORE_H
#define FFGUITOOL_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct FFGUIEngine FFGUIEngine;

typedef struct FFGUIPreviewPair {
    uint32_t width;
    uint32_t height;
    const uint8_t *before_bgra;
    size_t before_len;
    const uint8_t *after_bgra;
    size_t after_len;
    double timestamp;
    double duration;
} FFGUIPreviewPair;

typedef void (*FFGUIEventCallback)(const char *event_json, void *user_data);

/* Returns BRIDGE_API_VERSION (currently 1). */
uint32_t ffgui_bridge_api_version(void);

/* Creates a thread-safe native libff engine handle (returns NULL on init failure). */
FFGUIEngine *ffgui_engine_new(void);

/* Cancels any running jobs and destroys the engine handle. */
void ffgui_engine_free(FFGUIEngine *engine);

/*
 * Dispatches any `BridgeCommand` JSON (e.g. get_capabilities, get_design_spec,
 * list_presets, probe_media, plan_batch, analyze_media, compose_media, cancel_job)
 * and returns a heap-allocated `BridgeResponse` JSON string.
 */
char *ffgui_engine_dispatch_json(const FFGUIEngine *engine, const char *command_json);

/*
 * Runs a batch transcode job synchronously on the caller's background queue, invoking
 * `callback` with `BridgeEvent` JSON payloads (job_started, item_started, item_progress,
 * item_finished, job_finished). Safe to cancel from another thread via `ffgui_engine_cancel_job`.
 */
bool ffgui_engine_run_batch(
    const FFGUIEngine *engine,
    uint64_t job_id,
    const char *requests_json,
    const char *options_json,
    FFGUIEventCallback callback,
    void *user_data
);

/* Cooperatively cancels a running batch job. Returns true if the job was active. */
bool ffgui_engine_cancel_job(const FFGUIEngine *engine, uint64_t job_id);

/* Renders an in-memory Before/After BGRA8 preview pair ready for CGImage / UIImage / NSImage. */
FFGUIPreviewPair *ffgui_engine_render_preview_pair(
    const FFGUIEngine *engine,
    const char *path_utf8,
    double timestamp,
    uint32_t max_edge,
    const char *settings_json
);

void ffgui_preview_pair_free(FFGUIPreviewPair *pair);
void ffgui_string_free(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* FFGUITOOL_CORE_H */
