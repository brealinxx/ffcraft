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
pub use media::{ImportEvent, Tools, discover, probe, probe_native};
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
