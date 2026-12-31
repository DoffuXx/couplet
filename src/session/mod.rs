//! One Claude Code session per item: opened in tmux, resumed later, and followed
//! through hooks while it runs.

mod hooks;
mod launch;
mod plugin;
mod tmux;

pub use hooks::report as report_hook;
pub use launch::{LaunchOptions, Opened, PaneOptions, Sessions, run_in_pane};
pub use tmux::{Tag, close_all, current_tag, focus_process, is_inside_tmux, is_pane_visible};
