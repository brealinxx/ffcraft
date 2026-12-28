//! Portable Windows-trial media pipeline. No GPUI, user workspace or shell commands.
pub mod ai_agents;
pub mod command;
pub mod compose;
pub mod execute;
pub mod handoff;
pub mod mcp_status;
pub mod media;
pub mod metadata;
pub mod model;
pub mod pdf;
pub mod platform_bridge;
pub mod preset;
pub mod process;
mod rename;
pub use ai_agents::{
    AiAgentKind, AiAgentRunOutcome, AiAgentStatus, AiMediaTaskContext, DetectedAiAgent,
    build_agent_command, build_media_agent_prompt, detect_local_ai_agents,
    find_mcp_server_executable, parse_builtin_ffc_args, run_ai_media_task, write_mcp_bridge_config,
};
pub use command::{arguments, command_preview, fft_arguments, fft_command_preview, output_name};
pub use compose::{
    ComposeFileResult, ExtractedFrameInfo, SilenceAnalysisResult, SilenceIntervalInfo, SplitMode,
    SplitPartResult, concat_files, contact_sheet, detect_silence, extract_frames, extract_subtitle,
    image_audio_to_video, images_to_video, invert_remove_segments, reverse_media, split_media,
    stack_videos, trim_segments,
};
pub use execute::{
    BatchPlan, Event, Outcome, OutputOptions, Request, TestClipResult, analyze_audio_preview,
    detect_crop, encode_test_clip, execute, execute_native, plan, preview_options,
    render_preview_pair, stream_audio_preview, stream_preview, stream_preview_with_options,
};
pub use handoff::{HANDOFF_FILENAME, WorkspaceHandoff};
pub use libff;
pub use mcp_status::{
    McpClientConfigStatus, McpConnectionSummary, McpEventRecord, McpOverview, McpSessionGuard,
    McpSessionRecord, McpSessionState, clear_mcp_events, inspect_mcp_overview,
    known_client_configs, read_recent_mcp_events, record_mcp_event,
};
pub use media::{
    ImportEvent, Tools, discover, infer_mode_for_path, is_supported_in_mode, probe, probe_native,
};
pub use metadata::{
    default_clean_output_path, inspect_metadata, process_raster_image_native,
    should_use_rust_image_pipeline, strip_metadata,
};
pub use model::*;
pub use pdf::{
    images_to_pdf, pdf_compress, pdf_delete_pages, pdf_extract_images, pdf_extract_pages,
    pdf_merge, pdf_probe, pdf_rotate, pdf_split, pdf_to_images, pdf_watermark,
};
pub use platform_bridge::{
    BRIDGE_API_VERSION, BridgeAnalysisKind, BridgeCapabilities, BridgeCommand, BridgeComposeAction,
    BridgeEvent, BridgeHardwareDevice, BridgeMediaInfo, BridgeOutcome, BridgeOutputOptions,
    BridgePlanEntry, BridgePreviewPair, BridgeRequest, BridgeResponse, BridgeStreamSummary,
    PlatformEngineHandle, PlatformKind, StudioPalette, SurfaceRole, SurfaceToken, UiDesignSpec,
};
pub use preset::{Preset, builtin_presets};
pub use process::Cancellation;
pub use rename::rename_source;
pub type Result<T> = std::result::Result<T, String>;

/// Register platform-native image decoders & encoders (Windows WIC for `.jxr` / `.wdp` / `.hdp`
/// including HDR screenshots and native `.jxr` encoding) into `libff` once.
pub fn ensure_platform_image_decoders() {
    #[cfg(windows)]
    {
        fn decode_with_wic(
            path: &std::path::Path,
        ) -> std::result::Result<(u32, u32, Vec<u8>, bool), String> {
            ffcraft_windows_process::decode_wic_image_rgba(path)
                .map(|img| (img.width, img.height, img.rgba, img.is_hdr))
                .map_err(|e| e.to_string())
        }
        fn encode_jxr_with_wic(
            path: &std::path::Path,
            width: u32,
            height: u32,
            rgba: &[u8],
            quality: u8,
        ) -> std::result::Result<(), String> {
            ffcraft_windows_process::encode_wic_jxr_rgba(path, width, height, rgba, quality)
                .map_err(|e| e.to_string())
        }
        libff::register_external_image_decoder(decode_with_wic);
        libff::register_external_jxr_encoder(encode_jxr_with_wic);
    }
}

/// Strip Windows extended-length verbatim path prefixes (`\\?\C:\...` -> `C:\...`,
/// `\\?\UNC\server\share` -> `\\server\share`) while preserving device/volume paths.
pub fn strip_windows_verbatim(path: &std::path::Path) -> std::path::PathBuf {
    let Some(raw) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        return std::path::PathBuf::from(format!(r"\\{unc}"));
    }
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        let bytes = stripped.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            return std::path::PathBuf::from(stripped);
        }
    }
    path.to_path_buf()
}

/// Canonicalize `path` and remove Windows `\\?\` verbatim prefixes so paths stay clean
/// in UI displays, CLI previews, MCP payloads, and logs.
pub fn canonicalize_clean(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    path.canonicalize().map(|p| strip_windows_verbatim(&p))
}

/// Format any filesystem path cleanly for user-facing display without Windows `\\?\` prefixes.
pub fn display_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        raw.into_owned()
    }
}

#[cfg(test)]
mod path_clean_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn strips_windows_drive_and_unc_verbatim_prefixes() {
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\F:\Videos\demo.mp4")),
            Path::new(r"F:\Videos\demo.mp4")
        );
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\UNC\nas\media\clip.mov")),
            Path::new(r"\\nas\media\clip.mov")
        );
        assert_eq!(
            display_path(Path::new(r"\\?\C:\Users\demo\out.mp4")),
            r"C:\Users\demo\out.mp4"
        );
        // Volume GUID device paths are not drive paths and remain untouched by strip_windows_verbatim.
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\Volume{1234}\foo")),
            Path::new(r"\\?\Volume{1234}\foo")
        );
    }
}
