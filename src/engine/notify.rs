//! Desktop notifications.

use std::process::{Command, Stdio};

use crate::text;

/// Longest text that a notification shows.
const MAX_CHARS: usize = 240;

/// Shows a notification. A desktop without them is not an error.
///
/// Both texts can come from other people, so they are cleaned and passed as plain
/// arguments. No shell is involved.
pub fn notify(title: &str, body: &str) {
    let title = text::truncate(&text::single_line(title), 80);
    let body = text::truncate(&text::sanitize(body), MAX_CHARS);
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("osascript");
        command
            .args(["-e", "on run argv"])
            .args(["-e", "display notification (item 3 of argv) with title (item 2 of argv)"])
            .args(["-e", "end run"])
            // The first argument is ours. After it, a title such as `-e` is only text.
            .args(["Couplet", &title, &body]);
        command
    } else {
        let mut command = Command::new("notify-send");
        command.args(["--app-name=Couplet", "--", &title, &escape(&body)]);
        command
    };
    let child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut child) = child {
        // Collected in the background, so the process does not linger as a zombie.
        std::thread::spawn(move || child.wait());
    }
}

/// Notification servers read a little HTML in the body.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
