//! FFCraft desktop workspace UI.
mod activity;
mod ai_effects;
mod ai_history;
mod design_tokens;
mod input_field;
mod motion;
mod task_options;
mod ui_button;
mod workspace;
pub use workspace::{
    TrialWorkspace, forward_to_running_instance_if_alive, mark_desktop_instance_started,
    mark_desktop_instance_stopped,
};
