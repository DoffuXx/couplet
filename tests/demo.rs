//! Plays the demo in a real terminal, the way a person would.
//!
//! The demo is the real app: only `claude` and `gh` are stand-ins. tmux is the terminal,
//! on a server of its own, so nothing here can touch the sessions of the person who runs
//! the tests. Without tmux the tests say so and pass.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

/// How long the app may take to show something.
const PATIENCE: Duration = Duration::from_secs(20);

/// A tmux server with one window that plays the demo.
struct Terminal {
    dir: TempDir,
}

impl Terminal {
    /// Opens the demo, or gives nothing where there is no tmux.
    fn open(width: u16, height: u16) -> Option<Self> {
        Self::open_with_editor(width, height, "echo 'Written in the editor.' > \"$1\"")
    }

    /// The same, with a shell command for an editor. It gets the file as `$1`.
    fn open_with_editor(width: u16, height: u16, edit: &str) -> Option<Self> {
        if Command::new("tmux").arg("-V").stdout(Stdio::null()).status().is_err() {
            eprintln!("skipped, because tmux is not installed");
            return None;
        }
        let dir = tempfile::tempdir().expect("a folder");
        let editor = dir.path().join("editor");
        fs::write(&editor, format!("#!/bin/sh\n{edit}\n")).expect("editor");
        fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).expect("executable");

        let terminal = Self { dir };
        let (width, height) = (width.to_string(), height.to_string());
        let program = format!("exec '{}' demo", env!("CARGO_BIN_EXE_couplet"));
        let editor = format!("EDITOR={}", editor.display());
        fs::create_dir(terminal.temporary()).expect("a folder");
        let temporary = format!("TMPDIR={}", terminal.temporary().display());
        // The demo takes its look from the person's settings. Here they are always the same.
        let settings = terminal.dir.path().join("settings");
        fs::create_dir(&settings).expect("a folder");
        fs::write(settings.join("config.toml"), "[look]\nicons = 'plain'\n").expect("settings");
        let settings = format!("COUPLET_HOME={}", settings.display());
        terminal.tmux(&[
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-s",
            "demo",
            "-x",
            &width,
            "-y",
            &height,
            "-e",
            &editor,
            "-e",
            &temporary,
            "-e",
            &settings,
            "-e",
            "VISUAL=",
            &program,
        ]);
        terminal.tmux(&["set-option", "-g", "remain-on-exit", "on"]);
        terminal.sees("WEB-142");
        Some(terminal)
    }

    /// The folder for temporary files, with a sign in its name that needs care.
    fn temporary(&self) -> PathBuf {
        self.dir.path().join("sam's")
    }

    /// The settings file of the demo.
    fn settings(&self) -> String {
        fs::read_to_string(self.home().join("config.toml")).expect("settings")
    }

    /// The folder that the demo made for itself.
    fn home(&self) -> PathBuf {
        let demo = fs::read_dir(self.temporary()).expect("a folder").next().expect("the demo");
        demo.expect("a folder").path()
    }

    fn resize(&self, width: &str, height: &str) {
        self.tmux(&["resize-window", "-t", "demo", "-x", width, "-y", height]);
        thread::sleep(Duration::from_millis(300));
    }

    fn tmux(&self, args: &[&str]) -> Output {
        let socket = self.dir.path().join("socket");
        let mut command = Command::new("tmux");
        command.env_remove("TMUX").arg("-S").arg(socket).args(args);
        command.output().expect("tmux runs")
    }

    fn press(&self, keys: &[&str]) {
        for key in keys {
            self.tmux(&["send-keys", "-t", "demo:0.0", key]);
            thread::sleep(Duration::from_millis(60));
        }
    }

    /// Presses Enter after the time that it takes to read a question.
    fn read_and_agree(&self) {
        thread::sleep(Duration::from_millis(450));
        self.press(&["Enter"]);
    }

    fn screen(&self) -> String {
        let output = self.tmux(&["capture-pane", "-p", "-t", "demo:0.0"]);
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Waits until the screen shows a text.
    fn sees(&self, text: &str) {
        self.wait(text, |screen| screen.contains(text));
    }

    /// Waits until the screen no longer shows a text.
    fn misses(&self, text: &str) {
        self.wait(text, |screen| !screen.contains(text));
    }

    fn wait(&self, what: &str, is_there: impl Fn(&str) -> bool) {
        let started = Instant::now();
        while !is_there(&self.screen()) {
            let screen = self.screen();
            assert!(started.elapsed() < PATIENCE, "waited in vain for {what:?}:\n{screen}");
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits until the program has ended.
    fn ends(&self) {
        let started = Instant::now();
        loop {
            let output = self.tmux(&["display-message", "-p", "-t", "demo:0.0", "#{pane_dead}"]);
            if output.stdout.starts_with(b"1") {
                return;
            }
            assert!(started.elapsed() < PATIENCE, "still runs:\n{}", self.screen());
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// The folders that a demo left behind.
    fn leftovers(&self) -> usize {
        let entries = fs::read_dir(self.temporary()).expect("readable");
        let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
        names.filter(|name| name.starts_with("couplet-demo-")).count()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
    }
}

#[test]
fn a_reply_is_sent_once_and_only_after_the_question() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter", "s"]);
    terminal.sees("Send this to ClickUp WEB-142?");
    terminal.press(&["Escape"]);
    terminal.misses("Send this to");
    // A number only chooses. Enter sends, and a second try finds it on its way.
    terminal.press(&["s", "1"]);
    terminal.sees("Send this to");
    terminal.read_and_agree();
    terminal.press(&["s"]);
    terminal.sees("on the way");
    terminal.sees("It is in Waiting now");
    terminal.press(&["Escape", "Escape", "2"]);
    terminal.sees("Sticky header");
    // What is typed after a refused key may not act on the inbox.
    thread::sleep(Duration::from_millis(500));
    terminal.press(&["s", "d", "d"]);
    terminal.sees("You answered already");
}

#[test]
fn words_after_a_refused_key_never_act_on_the_inbox() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "h", "o", "s", "t", "i", "n", "g", "Enter"]);
    terminal.press(&["w", "r", "e", "m", "i", "n", "d", "Space", "d"]);
    terminal.sees("no place for a reply");
    // Enter ends a sentence that is typed without looking, so it closes nothing.
    terminal.press(&["Enter", "d", "Escape"]);
    terminal.sees("Inbox 7");
}

#[test]
fn a_key_right_after_the_list_moved_by_itself_only_says_so() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["j", "j", "j"]);
    terminal.sees("Tomasz gets the numbers");
    terminal.press(&["r"]);
    terminal.sees("Inbox 6");
    terminal.press(&["d"]);
    terminal.sees("Press it again if you mean it");
    terminal.sees("Inbox 6");
    terminal.press(&["g", "d", "3", "d", "1", "j", "d"]);
    terminal.sees("Inbox 5");
    terminal.sees("Later 1");
}

#[test]
fn undo_means_the_last_key_and_not_what_claude_finished() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter"]);
    terminal.press(&["w", "s", "o", "o", "n", "Enter", "d"]);
    terminal.sees("which is in Done now");
    terminal.press(&["u"]);
    terminal.sees("Undone: ");
    terminal.sees("│ Soon.");
}

#[test]
fn a_secret_is_told_before_it_is_sent() {
    let edit = "echo 'password: hunter2' > \"$1\"";
    let Some(terminal) = Terminal::open_with_editor(120, 40, edit) else { return };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter", "e"]);
    terminal.sees("hunter2");
    terminal.press(&["s"]);
    terminal.sees("holds a password");
    terminal.sees("❯ 4. Edit it first");
}

#[test]
fn a_command_is_found_by_its_words() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&[":", "t", "h", "e", "m", "e", "Enter"]);
    terminal.sees("Background");
    terminal.press(&["Escape", ":", "p", "r", "i", "v", "a", "c", "y", "Enter"]);
    terminal.sees("To your apps");
    // One Ctrl+C too many, after a session, closes nothing.
    terminal.press(&["Escape", "C-c"]);
    terminal.sees("again to quit");
    terminal.press(&["C-c"]);
    terminal.ends();
}

#[test]
fn an_item_comes_back_when_the_person_says() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "v", "o", "u", "c", "h", "Enter"]);
    terminal.press(&["z", "2", "d"]);
    terminal.sees("Back ");
    // Every letter went into the field, and nothing happens before Enter.
    terminal.sees("Later 1");
    terminal.press(&["Enter"]);
    terminal.sees("Later 2");
    terminal.sees("Inbox 6");
}

#[test]
fn many_are_only_finished_after_a_question_and_undo_stays_in_the_search() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "h", "e", "a", "d", "e", "r", "Enter", "d"]);
    terminal.sees("Done: ");
    terminal.press(&["u"]);
    terminal.sees("Undone");
    terminal.sees(" found");
}

#[test]
fn an_item_is_deleted_after_a_question() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "v", "o", "u", "c", "h", "Enter", ":", "f", "o", "r", "g", "e", "t"]);
    terminal.press(&["Enter"]);
    terminal.sees("for good?");
    terminal.press(&["Enter", "y"]);
    terminal.sees("Deleted");
    terminal.sees("Inbox 6");
    terminal.press(&["Escape", ":", "s", "t", "a", "n", "d", "u", "p", "Enter"]);
    terminal.sees("copy it with links");
}

#[test]
fn selected_items_are_prepared_with_one_question() {
    let Some(terminal) = Terminal::open(150, 40) else { return };
    terminal.press(&["/", "t", "o", "m", "a", "s", "z", "Enter", "V", "b"]);
    terminal.sees("Which folder is");
    terminal.press(&["Enter"]);
    terminal.sees("Sessions 4");
}

#[test]
fn the_next_waiting_session_opens_also_when_it_was_only_prepared() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "w", "i", "n", "s", "Enter", "b"]);
    terminal.sees("Shall I go on?");
    let names = || {
        let output = terminal.tmux(&["list-windows", "-t", "demo", "-F", "#{window_name}"]);
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    for name in ["web-138", "which-discount"] {
        terminal.press(&["N"]);
        let started = Instant::now();
        while !names().contains(name) {
            assert!(started.elapsed() < PATIENCE, "no {name} in {}", names());
            thread::sleep(Duration::from_millis(50));
        }
        terminal.tmux(&["select-window", "-t", "demo:0"]);
        thread::sleep(Duration::from_millis(300));
    }
}

#[test]
fn keys_still_work_after_the_editor() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "v", "o", "u", "c", "h", "e", "r", "Enter", "e"]);
    terminal.sees("Written in the editor.");
    terminal.press(&["?"]);
    terminal.sees("Open its Claude session");
    terminal.press(&["Escape", "q"]);
    terminal.ends();
    assert_eq!(terminal.leftovers(), 0);
}

#[test]
fn finishing_can_be_undone() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.sees("Inbox 7");
    terminal.press(&["Space", "Space", "d"]);
    terminal.sees("Inbox 5");
    terminal.press(&["u"]);
    terminal.sees("Inbox 7");
}

#[test]
fn a_session_opens_in_tmux_and_the_inbox_follows_it() {
    let Some(terminal) = Terminal::open(200, 50) else { return };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter", "a"]);
    let started = Instant::now();
    while terminal.tmux(&["list-panes", "-s", "-t", "demo"]).stdout.split(|it| *it == b'\n').count()
        < 3
    {
        assert!(started.elapsed() < PATIENCE, "no second pane:\n{}", terminal.screen());
        thread::sleep(Duration::from_millis(50));
    }
    terminal.sees("Sessions 2");
}

#[test]
fn nothing_is_sent_that_was_not_on_the_screen() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter", "s"]);
    terminal.sees("Send this to");
    for (width, height) in [("40", "10"), ("20", "5")] {
        terminal.resize(width, height);
        terminal.press(&["Enter", "Enter", "Enter"]);
    }
    // Esc and a quick next key arrive as one key with Alt.
    terminal.resize("120", "40");
    terminal.sees("Send this to");
    terminal.press(&["M-1"]);
    terminal.misses("Send this to");
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter", "s"]);
    terminal.sees("Send this to");
}

#[test]
fn every_word_was_on_the_screen_before_it_is_sent() {
    let edit = "seq -f 'w%g' 330 | tr '\\n' ' ' > \"$1\"";
    let Some(terminal) = Terminal::open_with_editor(50, 20, edit) else { return };
    let mut seen = BTreeSet::new();
    let mut look = || {
        thread::sleep(Duration::from_millis(150));
        for line in terminal.screen().lines().filter_map(|line| line.trim().strip_prefix("│ w")) {
            seen.extend(
                line.split_whitespace().map(|word| word.trim_start_matches('w').to_owned()),
            );
        }
    };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter", "e"]);
    thread::sleep(Duration::from_millis(500));
    terminal.press(&["s"]);
    terminal.sees("Send this to");
    look();
    // The lines break at other words after each of these, so reading starts again.
    for (width, height) in [("50", "20"), ("150", "20"), ("70", "22")] {
        terminal.resize(width, height);
        look();
        for _ in 0..4 {
            terminal.press(&["Space"]);
            look();
        }
    }
    while terminal.screen().contains("Send this to") {
        terminal.press(&["Enter"]);
        look();
    }
    terminal.sees("Sent");
    let missing: Vec<_> = (1..=330).filter(|word| !seen.contains(&word.to_string())).collect();
    assert!(missing.is_empty(), "never shown: {missing:?}");
}

#[test]
fn news_is_told_before_a_reply_that_does_not_know_it() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter"]);
    // The check finds a message that is older than this reply.
    terminal.press(&["w", "s", "o", "o", "n", "Enter"]);
    terminal.sees("from your words");
    terminal.press(&["r", "s"]);
    terminal.sees("Send this to");
    terminal.sees("does not know");
    // Enter may have been on its way already, so it must not send now.
    terminal.sees("❯ 4. Edit it first");
}

#[test]
fn a_check_never_hands_a_key_to_the_next_item() {
    let Some(terminal) = Terminal::open(150, 40) else { return };
    let hosting = ["/", "h", "o", "s", "t", "i", "n", "g", "Enter"];
    // While the question is open, the check finds that this item is finished.
    terminal.press(&hosting);
    terminal.press(&["r", "z"]);
    terminal.sees("When should \"Send the hosting costs");
    terminal.sees("Inbox 6");
    terminal.press(&["Enter"]);
    terminal.sees("It changed in the meantime");
    terminal.sees("Later 1");
}

#[test]
fn a_mark_goes_when_its_item_leaves_the_list() {
    let Some(terminal) = Terminal::open(150, 40) else { return };
    terminal.press(&["j", "j", "j", "Space"]);
    terminal.sees("1 marked");
    terminal.press(&["r"]);
    terminal.misses("1 marked");
    terminal.sees("Inbox 6");
    terminal.press(&["d"]);
    terminal.sees("Inbox 5");
}

#[test]
fn a_failed_editor_does_not_bring_old_words_back() {
    let Some(terminal) = Terminal::open_with_editor(
        120,
        40,
        "test -e \"$1.again\" || { touch \"$1.again\"; exit 1; }",
    ) else {
        return;
    };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter", "e"]);
    terminal.sees("ended with an error");
    terminal.press(&["w", "n", "e", "w", "Enter"]);
    terminal.sees("│ New.");
    terminal.press(&["e"]);
    terminal.sees("ended with an error");
    terminal.press(&["e"]);
    thread::sleep(Duration::from_millis(500));
    terminal.sees("│ New.");
}

#[test]
fn a_text_field_loses_no_words() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["n", "o", "n", "e", "Space", "t", "w", "o", "M-BSpace"]);
    terminal.sees("❯ one ▏");
    terminal.press(&["Escape"]);
    terminal.sees("n brings your words back");
    terminal.press(&["n"]);
    terminal.sees("❯ one▏");
}

#[test]
fn a_background_session_says_when_it_is_ready() {
    let Some(terminal) = Terminal::open(150, 40) else { return };
    terminal.press(&["/", "w", "i", "n", "s", "Enter", "b"]);
    terminal.sees("working");
    terminal.sees("Shall I go on?");
}

#[test]
fn it_stays_usable_in_a_tiny_window() {
    let Some(terminal) = Terminal::open(80, 24) else { return };
    for size in [("30", "8"), ("10", "3"), ("1", "1"), ("200", "50")] {
        terminal.tmux(&["resize-window", "-t", "demo", "-x", size.0, "-y", size.1]);
        terminal.press(&["j", "?", "Space", "Escape", "Enter", "Escape", "s", "Escape"]);
    }
    terminal.sees("Product photos");
    terminal.press(&["q"]);
    terminal.ends();
}

#[test]
fn a_closed_window_leaves_nothing_behind() {
    let Some(terminal) = Terminal::open(100, 30) else { return };
    let output = terminal.tmux(&["display-message", "-p", "-t", "demo:0.0", "#{pane_pid}"]);
    let pid = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    assert!(!pid.is_empty());
    terminal.tmux(&["kill-server"]);

    let is_running = || {
        let mut kill = Command::new("kill");
        kill.args(["-0", &pid]).stderr(Stdio::null()).status().expect("kill runs").success()
    };
    let started = Instant::now();
    while is_running() {
        assert!(started.elapsed() < PATIENCE, "the demo still runs");
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(terminal.leftovers(), 0);
}

#[test]
fn settings_show_at_once_and_stay_only_when_saved() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.sees("CU WEB-138");
    terminal.press(&[",", "l"]);
    terminal.sees("Gruvbox dark  (2 of 12)");
    terminal.press(&["j", "j", "l"]);
    terminal.misses("CU WEB-138");
    terminal.press(&["Escape"]);
    terminal.sees("CU WEB-138");
    assert!(!terminal.settings().contains("gruvbox-dark"));

    terminal.press(&[",", "h", "Enter"]);
    terminal.sees("The new settings are in use");
    assert!(terminal.settings().contains("theme = \"terminal\""));
    assert!(terminal.settings().contains("icons = \"plain\""));
    terminal.press(&["r"]);
    terminal.sees("Inbox 6");
}

#[test]
fn a_mistake_in_the_settings_changes_nothing() {
    let edit = "printf '[keys]\\n\"ctrl+n\" = \"fly\"\\n' >> \"$1\"";
    let Some(terminal) = Terminal::open_with_editor(150, 40, edit) else { return };
    terminal.press(&[",", "e"]);
    terminal.sees("there is no `fly`");
    terminal.press(&["j"]);
    terminal.sees("CU WEB-142");
}

#[test]
fn own_keys_work_once_the_editor_is_closed() {
    let edit = "printf '[keys]\\n\"ctrl+n\" = \"note\"\\n' >> \"$1\"";
    let Some(terminal) = Terminal::open_with_editor(150, 40, edit) else { return };
    terminal.press(&[",", "e"]);
    terminal.sees("The new settings are in use");
    terminal.press(&["C-n"]);
    terminal.sees("What do you want to remember?");
    terminal.press(&["Escape", "?", "G"]);
    terminal.sees("ctrl+n");
}

#[test]
fn vim_keys_go_everywhere() {
    let Some(terminal) = Terminal::open(80, 24) else { return };
    terminal.press(&["G", "l"]);
    terminal.sees("WEB-120 New footer");
    terminal.press(&["h", "g", "g", "}", "l"]);
    terminal.sees("WEB-142 Sticky header");
    terminal.press(&["h", "L", "L"]);
    terminal.sees("WEB-131");
    terminal.press(&["H", "H", "c"]);
    terminal.sees("What changed in Couplet");
    terminal.press(&["G", "Escape", "/", "f", "o", "o", "t", "C-n", "C-p"]);
    terminal.sees("found");
}

#[test]
fn a_letter_typed_with_alt_never_acts_on_the_inbox() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["n", "h", "i", "M-q"]);
    terminal.sees("n brings your words back");
    terminal.press(&["j"]);
    terminal.sees("Inbox 7");
}

#[test]
fn a_theme_with_a_mistake_is_never_saved() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    let themes = terminal.home().join("themes");
    fs::create_dir_all(&themes).expect("a folder");
    fs::write(themes.join("mine.toml"), "label = 'Mine'\n[colors]\ntext = 'greenish'\n")
        .expect("a theme");
    // The own theme is the last one.
    terminal.press(&[",", "h", "Enter"]);
    terminal.sees("mine.toml: line 3, `text = 'greenish'`");
    terminal.sees("Notifications");
    assert!(!terminal.settings().contains("mine"));
    terminal.press(&["Escape", "j"]);
    terminal.misses("greenish");
}

#[test]
fn settings_in_a_tiny_window_only_name_keys_that_work() {
    let Some(terminal) = Terminal::open(100, 30) else { return };
    terminal.resize("40", "11");
    terminal.press(&[","]);
    terminal.sees("h l change");
    terminal.misses("Space");
}

#[test]
fn a_check_can_be_followed_and_clears_what_is_over() {
    let Some(demo) = Terminal::open(150, 45) else { return };
    demo.sees("WEB-120");
    demo.press(&["r"]);
    demo.sees("checking 0:0");
    demo.press(&["f"]);
    demo.sees("What Claude is doing");
    demo.sees("not read yet");
    demo.sees("Looking whether");
    demo.sees("Finished WEB-120: Deployed this morning");
    demo.press(&["Escape"]);
    demo.misses("What Claude is doing");
    demo.misses("New footer");
    demo.press(&["4"]);
    demo.sees("New footer");

    // Nobody is overruled twice.
    demo.press(&["/", "f", "o", "o", "t", "Enter", "d"]);
    demo.sees("Back in the inbox");
    demo.press(&["Escape", "1"]);
    demo.sees("New footer");
}

#[test]
fn the_command_line_goes_back_to_a_session() {
    let Some(demo) = Terminal::open(150, 45) else { return };
    let couplet = |args: &str| {
        let home = demo.home();
        let program = env!("CARGO_BIN_EXE_couplet");
        let command = format!("COUPLET_HOME=\"{}\" '{program}' {args}; sleep 60", home.display());
        demo.tmux(&["respawn-pane", "-k", "-t", "demo:1", &command]);
    };
    demo.tmux(&["new-window", "-d", "-t", "demo:1", "sleep 60"]);
    let shown = || {
        let output = demo.tmux(&["capture-pane", "-p", "-t", "demo:1.0"]);
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let sees = |text: &str| {
        let started = Instant::now();
        while !shown().contains(text) {
            assert!(started.elapsed() < PATIENCE, "waited in vain for {text:?}:\n{}", shown());
            thread::sleep(Duration::from_millis(50));
        }
    };
    couplet("--resume");
    sees("Elsewhere on this machine");
    sees("WEB-138");
    couplet("--resume web-142");
    sees("WEB-142 has no session yet. Press a to start one");
    couplet("--resume nonsense");
    sees("No item fits \"nonsense\"");
    couplet("--continue");
    demo.sees("WEB-142");
    let panes = || {
        let output = demo.tmux(&["list-panes", "-a", "-F", "#{pane_start_command}"]);
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let started = Instant::now();
    while !panes().contains(" pane ") {
        assert!(started.elapsed() < PATIENCE, "no session opened:\n{}\n{}", panes(), shown());
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn apps_are_turned_off_and_added_from_the_inbox() {
    let edit = "sed -i.old 's/My app/Mine/' \"$1\"";
    let Some(terminal) = Terminal::open_with_editor(120, 40, edit) else { return };
    terminal.press(&["I"]);
    terminal.sees("[x] clickup");
    terminal.press(&["Enter"]);
    terminal.sees("[ ] clickup");
    terminal.press(&["Enter"]);
    terminal.sees("[x] clickup");
    terminal.press(&["j", "j", "j", "j", "j", "j", "j", "Enter", "m", "i", "n", "e", "Enter"]);
    terminal.sees("The new settings are in use");
    terminal.press(&["I"]);
    terminal.sees("[x] mine");
    assert!(terminal.settings().contains("\"mine\""), "{}", terminal.settings());
}

#[test]
fn steps_are_ticked_in_the_details() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["Enter"]);
    terminal.sees("Enter ticks");
    let before = terminal.screen();
    terminal.press(&["Enter"]);
    terminal.wait("a tick", |screen| screen.matches('■').count() > before.matches('■').count());
    terminal.press(&["Enter"]);
    terminal.wait("no tick", |screen| screen.matches('■').count() == before.matches('■').count());
}

#[test]
fn claude_is_told_the_next_thing_from_the_inbox() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    // WEB-138 asks for a permission, and that is only given where it can be seen.
    terminal.press(&["T"]);
    terminal.sees("so you see what you allow");
    terminal.press(&["Escape", "/", "v", "o", "u", "c", "h", "Enter", "a"]);
    thread::sleep(Duration::from_millis(800));
    terminal.tmux(&["select-window", "-t", "demo:0"]);
    terminal.sees("your turn");
    terminal.press(&["T", "g", "o", "Enter"]);
    terminal.sees("Edits header.css");
    terminal.sees("The next step is ready");
}

#[test]
fn the_order_can_be_turned_around() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    let is_first = |screen: &str, one: &str, other: &str| screen.find(one) < screen.find(other);
    terminal.wait("newest", |it| is_first(it, "Which discount", "Access to the photo"));
    terminal.press(&["O"]);
    terminal.wait("oldest", |it| is_first(it, "Access to the photo", "Which discount"));
}

#[test]
fn the_brief_leads_to_an_item() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["B"]);
    terminal.sees("5 items need you");
    terminal.press(&["3"]);
    terminal.misses("5 items need you");
    terminal.sees("Aisha Bello mentioned you");
}

#[test]
fn a_short_answer_goes_to_the_question_and_not_out() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "d", "i", "s", "c", "o", "u", "n", "t", "Enter", "w"]);
    terminal.sees("Tomasz knows the rule");
    terminal.press(&["Down", "C-n", "Enter"]);
    terminal.sees("Send this to Slack #bike-shop?");
    terminal.sees("│ The voucher wins, never both.");
    // The order was not looked up yet, so the work is not over.
    terminal.sees("❯ 2. Send, and I still have work here");
    terminal.press(&["Escape"]);
    terminal.sees("yours, not sent");
}

#[test]
fn somebody_else_can_have_an_item() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "d", "i", "s", "c", "o", "u", "n", "t", "Enter"]);
    terminal.press(&["M", "t", "o", "m", "Space", "3", "d"]);
    terminal.sees("Tomasz Nowak has it. It comes back");
    terminal.misses("has that name yet");
    terminal.press(&["Enter"]);
    terminal.sees("Tomasz Nowak has it now");
    terminal.press(&["Escape", "2"]);
    terminal.sees("Tomasz Nowak  1");
    terminal.press(&["1", "u"]);
    terminal.sees("Inbox 7");
}

#[test]
fn urgency_and_reminders_are_the_persons_own() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "d", "i", "s", "c", "o", "u", "n", "t", "Enter", "+"]);
    terminal.sees("Now. Press u to undo");
    terminal.press(&["Escape", "n", "C", "a", "l", "l", "Space", "@", "3", "d"]);
    terminal.sees("Comes back");
    terminal.press(&["Enter"]);
    terminal.sees("Later 2");
}

#[test]
fn a_name_for_a_hand_over_is_asked_again_when_the_day_is_wrong() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["M", "j", "o", "n", "Space", "2", "5", ":", "0", "0", "Enter"]);
    terminal.sees("I can't read when");
    terminal.press(&["Escape", "j", "M"]);
    // The words belong to the item that they were typed for.
    terminal.sees("a name, and a day");
    terminal.press(&["Escape", "k", "M", "C-u", "@", "f", "r", "i", "Enter"]);
    terminal.sees("Write a name first");
}

#[test]
fn what_claude_was_told_can_be_taken_back() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&[":", "r", "e", "m", "e", "m", "b", "e", "r", "Enter"]);
    terminal.sees("What should Claude know about you?");
    terminal.press(&["b", "r", "i", "e", "f", "Enter"]);
    terminal.sees("Claude knows it from now on");
    terminal.press(&["u"]);
    terminal.sees("Claude forgot it");
}

#[test]
fn a_promise_comes_back_at_its_time() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "d", "i", "s", "c", "o", "u", "n", "t", "Enter", "w", "Down", "Enter"]);
    terminal.sees("❯ 5. Send, and remind me");
    terminal.read_and_agree();
    terminal.sees("It comes back");
    terminal.press(&["Escape", "3"]);
    terminal.sees("Later 2");
}

#[test]
fn a_question_about_the_inbox_leads_to_its_items() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["Q", "v", "o", "u", "c", "h", "e", "r", "s", "Enter"]);
    terminal.sees("Claude looks through your inbox");
    terminal.sees("These fit your question");
    // Letters go into the next question and never to the inbox.
    terminal.press(&["1", "Space", "d", "u"]);
    terminal.sees("1 du");
    terminal.press(&["C-u", "1", "Enter"]);
    terminal.misses("Ask about your inbox");
    terminal.sees("Inbox 7");
    // The answer is still there for the next item.
    terminal.press(&["Q"]);
    terminal.sees("These fit your question");
}

#[test]
fn a_muted_item_stays_away_after_a_check() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "h", "e", "a", "d", "e", "r", "Enter"]);
    terminal.press(&[":", "m", "u", "t", "e", "Enter"]);
    terminal.sees("Muted for good");
    terminal.press(&["Escape", "r"]);
    terminal.sees("Finished elsewhere");
    terminal.press(&["4"]);
    terminal.sees("Muted. Sam Rivera");
    terminal.press(&["1", "u"]);
    terminal.sees("Undone: Sticky header");
}

#[test]
fn a_style_is_kept_only_after_a_look() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&[":", "l", "e", "a", "r", "n", "Enter"]);
    terminal.sees("Let Claude read 5 messages that you wrote?");
    terminal.press(&["y"]);
    terminal.sees("Asks with a real question");
    terminal.press(&["Enter"]);
    terminal.sees("Replies sound like you from now on");
    let file = terminal.home().join("prompts/my-style.md");
    assert!(fs::read_to_string(&file).expect("the style").contains("- No greeting"));
    terminal.press(&["u"]);
    terminal.sees("Replies are written as before");
    assert!(!fs::read_to_string(&file).expect("the style").contains("- No greeting"));
}

#[test]
fn a_skill_starts_the_session_of_an_item() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "s", "t", "i", "c", "k", "y", "Enter", "S"]);
    terminal.sees("explain-to-client");
    terminal.press(&["t", "e", "s", "t"]);
    terminal.sees("❯ test-plan");
    terminal.press(&["Enter"]);
    terminal.wait("the session", |_| {
        let output = terminal.tmux(&["capture-pane", "-p", "-J", "-t", "demo:1"]);
        let link = "> /test-plan WEB-142 https://app.clickup.com/t/demo142";
        String::from_utf8_lossy(&output.stdout).contains(link)
    });
}

#[test]
fn the_inbox_can_be_sorted_by_topic() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["#"]);
    terminal.sees("Product photos  2");
    terminal.press(&["/", "d", "i", "s", "c", "o", "u", "n", "t", "Enter"]);
    terminal.press(&[":", "t", "o", "p", "i", "c", "Enter"]);
    terminal.sees("about?");
    terminal.press(&["p", "h", "o", "t", "Down", "Enter", "Escape"]);
    terminal.sees("Product photos  3");
    terminal.press(&["u"]);
    terminal.sees("Product photos  2");
    terminal.press(&["#"]);
    terminal.sees("Can wait  1");
    // The same item stays selected, or the next key would act on another one.
    terminal.press(&["j", "j", "j", "#"]);
    terminal.sees("it-support-desk messaged you");
    terminal.press(&["#"]);
    terminal.sees("it-support-desk messaged you");
}

#[test]
fn undo_of_a_topic_keeps_the_news() {
    let Some(terminal) = Terminal::open(150, 40) else { return };
    terminal.press(&["j", ":"]);
    terminal.press(&["topic"]);
    terminal.press(&["Enter"]);
    terminal.press(&["Acme"]);
    terminal.press(&["Enter"]);
    terminal.sees("Acme: WEB-142");
    terminal.press(&["r"]);
    terminal.sees("They moved the demo to 15:00");
    terminal.press(&["u"]);
    terminal.sees("Undone");
    terminal.sees("They moved the demo to 15:00");
}

#[test]
fn what_was_undone_can_be_done_again() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["j", "d"]);
    terminal.sees("Inbox 6");
    terminal.press(&["u"]);
    terminal.sees("Inbox 7");
    terminal.press(&["C-r"]);
    terminal.sees("Redone: ");
    terminal.sees("Inbox 6");
    // And it is in the log only once.
    assert_eq!(run(&terminal.home(), &["standup"]).matches("Sticky header").count(), 1);
    terminal.press(&["u"]);
    terminal.sees("Inbox 7");
    terminal.press(&["z", "Enter", "C-r"]);
    terminal.sees("Nothing to do again");
    terminal.press(&[":", "m", "e", "s", "s", "a", "g", "e", "s", "Enter"]);
    terminal.sees("What was said at the bottom");
    terminal.sees("Redone: ");
}

#[test]
fn a_month_keeps_what_was_opened_again_by_mistake() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    let home = terminal.home();
    let before = run(&home, &["recap", "last"]) + &run(&home, &["recap"]);
    terminal.press(&["4", "j", "k", "d"]);
    terminal.sees("Back in the inbox");
    terminal.press(&["u"]);
    terminal.sees("Undone: ");
    assert_eq!(run(&home, &["recap", "last"]) + &run(&home, &["recap"]), before);

    // What somebody else has now is told too, and a page for others says nothing of Claude.
    terminal.press(&["1", "j", "k", "j", "M", "M", "i", "n", "a", "Enter"]);
    terminal.sees("has it now");
    let page = run(&home, &["recap", "--for-others"]);
    assert!(page.contains("## Handed to others"), "{page}");
    assert!(!page.contains("Claude"), "{page}");
}

#[test]
fn a_late_stop_starts_no_other_check() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["r"]);
    terminal.wait("the end", |screen| screen.contains("Inbox 5") && !screen.contains("checking"));
    terminal.press(&["r"]);
    terminal.sees("That check was done already");
    terminal.press(&["?"]);
    terminal.sees("A key with this sign uses your Claude limits. Usually about");
}

#[test]
fn a_topic_is_forgotten_with_its_files_or_without() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    let home = terminal.home();
    let folder = home.join("notes");
    let settings = format!("markdown = '{}'\n{}", folder.display(), terminal.settings());
    let settings = settings.replace("sam's", "sam\\u0027s").replace('\'', "\"");
    fs::write(home.join("config.toml"), settings).expect("settings");
    run(&home, &["add", "Call the printer"]);
    let notes = || {
        let files = fs::read_dir(&folder).expect("a folder").flatten();
        files.map(|file| file.path()).collect::<Vec<_>>()
    };
    let [note] = &notes()[..] else { panic!("one file") };
    let text = fs::read_to_string(note).expect("file") + "\nA thought of my own\n";
    fs::write(note, text).expect("written");

    terminal.press(&["/", "p", "r", "i", "n", "t", "e", "r", "Enter"]);
    terminal.press(&[":", "f", "o", "r", "g", "e", "t", "Enter"]);
    terminal.sees("This Markdown file goes too with what you wrote into it");
    terminal.press(&["k"]);
    terminal.sees("Its files are still there");
    assert_eq!(notes().len(), 1);

    terminal.press(&["/", "C-u", "c", "h", "e", "c", "k", "o", "u", "t", "Enter", "V"]);
    terminal.press(&[":", "f", "o", "r", "g", "e", "t", "Enter"]);
    terminal.sees("Delete these ");
    terminal.press(&["y"]);
    terminal.sees("Deleted these ");
    assert!(!run(&home, &["list", "--json"]).contains("Which discount wins"));

    let out = home.join("out");
    let said = run(&home, &["export", &out.display().to_string()]);
    assert!(said.contains("one Markdown file for each"), "{said}");
    assert!(fs::read_dir(out).expect("a folder").count() > 5);
}

#[test]
fn own_words_go_out_as_they_are() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["/", "d", "i", "s", "c", "o", "u", "n", "t", "Enter", "w"]);
    terminal.press(&["O", "n", "Space", "i", "t", "!", "Tab"]);
    terminal.sees("Send this to Slack #bike-shop?");
    terminal.sees("│ On it!");
    terminal.read_and_agree();
    terminal.misses("Send this to");
    terminal.sees("You wrote last");
    terminal.press(&["u"]);
    terminal.sees("is sent. That can't be undone");
    terminal.press(&["u"]);
    terminal.sees("Nothing to undo");
}

#[test]
fn everyday_words_find_the_way_back() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["j", "d"]);
    terminal.sees("Inbox 6");
    terminal.press(&[":", "g", "o", "Space", "b", "a", "c", "k", "Enter"]);
    terminal.sees("Undone: ");
    terminal.sees("Inbox 7");
}

#[test]
fn the_shell_and_back() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    let demo = format!(
        "TMPDIR='{}' '{}' demo",
        terminal.dir.path().display(),
        env!("CARGO_BIN_EXE_couplet")
    );
    terminal.tmux(&["respawn-pane", "-k", "-t", "demo:0.0", "bash --norc -i"]);
    terminal.press(&[&demo, "Enter"]);
    terminal.sees("WEB-142");
    terminal.press(&["C-z"]);
    terminal.sees("Stopped");
    terminal.press(&["fg", "Enter"]);
    terminal.sees("Inbox 7");
    terminal.press(&["q"]);
    terminal.misses("Inbox 7");
}

#[test]
fn a_double_press_is_one_press() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["j"]);
    // In one call, so that no time passes between them.
    terminal.tmux(&["send-keys", "-t", "demo:0.0", "d", "d"]);
    terminal.sees("Inbox 6");
    terminal.press(&["u", "/", "s", "t", "i", "c", "k", "y", "Enter"]);
    terminal.sees("drafted by Claude, not sent");
    terminal.tmux(&["send-keys", "-t", "demo:0.0", "s", "Enter"]);
    terminal.sees("press Enter again");
    terminal.sees("Send this to ClickUp WEB-142?");
}

#[test]
fn an_item_is_read_again_after_the_check_that_runs() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["j", "r", "R"]);
    terminal.sees("is read again right after it");
    let home = terminal.home();
    terminal.wait("a second run", |_| run(&home, &["log"]).contains("Reading WEB-142 again"));
}

#[test]
fn a_failed_check_shows_in_every_window() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    let home = terminal.home();
    let settings = terminal.settings();
    let line = settings.lines().find(|line| line.starts_with("command = ")).expect("claude");
    let broken = settings.replace(line, "command = '/no/claude'");
    fs::write(home.join("config.toml"), broken).expect("settings");
    let printed = run(&home, &["morning"]);
    assert!(printed.starts_with("! The last check failed"), "{printed}");
    terminal.sees("! check failed");
    for (width, height) in [("80", "24"), ("46", "20")] {
        terminal.resize(width, height);
        terminal.sees("! The last check failed");
        terminal.wait("a sign at the top", |screen| {
            screen.starts_with('!') || screen.contains("! check")
        });
    }
}

#[test]
fn what_claude_gets_is_shown_word_for_word() {
    let Some(terminal) = Terminal::open(120, 40) else { return };
    terminal.press(&["P"]);
    terminal.sees("Then tell me the next step and wait for me.");
    terminal.sees("# WEB-138 · Product photos load too late");
}

#[test]
fn tabs_of_ones_own_keep_their_order() {
    let Some(terminal) = Terminal::open(140, 40) else { return };
    terminal.press(&["j", "F"]);
    terminal.sees("Where does WEB-142 belong?");
    terminal.press(&["Enter"]);
    terminal.sees("What is the tab called?");
    terminal.press(&["R", "e", "l", "e", "a", "s", "e", "Enter"]);
    terminal.sees("WEB-142 is in Release");
    terminal.press(&["F", "2"]);
    terminal.sees("Inbox 5");
    terminal.press(&["6"]);
    terminal.misses("WEB-138 Product photos");

    let is_above = |one: &str, other: &str| {
        terminal.wait(one, |screen| {
            let line = |text: &str| screen.lines().position(|line| line.contains(text));
            line(one).is_some() && line(one) < line(other)
        });
    };
    is_above("CU WEB-142", "SL Which discount");
    // Right after a number, a key for an item only says which one it is.
    terminal.press(&["j", "k", ">"]);
    is_above("SL Which discount", "CU WEB-142");
    terminal.press(&["d"]);
    terminal.sees("Release 1");
    terminal.press(&["u"]);
    terminal.sees("Release 2");
    is_above("SL Which discount", "CU WEB-142");

    // The inbox sorts itself, and says so.
    terminal.press(&["1", "j", "k", "<"]);
    terminal.sees("This tab sorts itself");
    terminal.press(&["F", "k", "k", "j", "Right", "Enter"]);
    terminal.sees("What is the tab called now?");
    // Whoever types a name there never changes a tab with it.
    terminal.press(&["Escape", "F", "k", "k", "j", "d", "e", "w"]);
    terminal.sees("❯ dew");
    terminal.press(&["Escape", "9"]);
    terminal.sees("There is no tab 9 yet");
    terminal.press(&["F", "k", "k", "j", "Right"]);
    terminal.sees("The tab Release");
    terminal.press(&["5"]);
    terminal.sees("Release is gone");
    terminal.sees("Inbox 7");
    terminal.press(&["u"]);
    terminal.sees("Release 2");
    terminal.press(&["C-r"]);
    terminal.sees("Redone. Your tabs");
    terminal.sees("Inbox 7");
}

#[test]
fn a_tab_fills_itself_and_has_a_month_of_its_own() {
    let Some(terminal) = Terminal::open(140, 45) else { return };
    terminal.press(&["Space", "F", "S", "h", "o", "p", "Enter"]);
    terminal.sees("WEB-138 is in Shop");
    terminal.press(&["F", "k", "k", "j", "Right", "2"]);
    terminal.sees("What goes into Shop by itself?");
    terminal.press(&["W", "E", "B", "-", "Enter"]);
    terminal.sees("went into Shop");
    terminal.sees("Shop 3");
    terminal.press(&["n", "C", "a", "l", "l", "Enter"]);
    terminal.sees("Inbox 5");

    let home = terminal.home();
    run(&home, &["done", "Call"]);
    let all = run(&home, &["recap"]);
    assert!(all.contains("## Your own notes") && all.contains("Call"), "{all}");
    let shop = run(&home, &["recap", "--tab", "shop"]);
    assert!(shop.contains(", Shop\n") && !shop.contains("Call"), "{shop}");
    assert!(!run(&home, &["standup"]).contains("Call"), "a note is nobody else's business");
    // A check can write the same thing again, and the standup must not call it done then.
    run(&home, &["done", "WEB-142"]);
    run(&home, &["check"]);
    let standup = run(&home, &["standup"]);
    let next = standup.split("**Next**").nth(1).expect("a part");
    assert!(next.contains("WEB-142") && !next.contains("done"), "{standup}");
}

#[test]
fn every_prompt_can_be_read_and_changed_from_where_it_is_used() {
    let edit = "echo 'Answer in one word.' > \"$1\"";
    let Some(terminal) = Terminal::open_with_editor(130, 40, edit) else { return };
    terminal.press(&["E"]);
    terminal.sees("Back to the inbox");
    terminal.press(&["Down"]);
    terminal.sees("# What to return");
    terminal.press(&["Escape"]);
    terminal.sees("Inbox 7");
    terminal.press(&["Q", "w", "h", "o", "C-o"]);
    let file = terminal.home().join("prompts/ask.md");
    terminal.wait("the prompt", |_| file.exists());
    // The words are still in the field.
    terminal.sees("❯ who");
    assert!(fs::read_to_string(file).expect("prompt").contains("Answer in one word."));
}

#[test]
fn each_task_gets_a_markdown_file_once_that_is_on() {
    let Some(terminal) = Terminal::open(130, 40) else { return };
    let folder = terminal.home().join("notes");
    let count = || fs::read_dir(&folder).map(Iterator::count).unwrap_or_default();
    let config = terminal.home().join("config.toml");
    let text = format!("markdown = '{}'\n{}", folder.display(), terminal.settings());
    fs::write(&config, text.replace("sam's", "sam\\u0027s").replace('\'', "\"")).expect("settings");
    assert_eq!(count(), 0);
    // Saving anything else in the dialog reads the file again.
    terminal.press(&[",", "j", "j", "j", "l", "Enter"]);
    terminal.sees("The new settings are in use");
    terminal.wait("files", |_| count() == 8);
    terminal.press(&["j", "d"]);
    terminal.sees("Inbox 6");
    let read = |start: &str| {
        let mut files = fs::read_dir(&folder).expect("folder").flatten();
        let file = files.find(|it| it.file_name().to_string_lossy().contains(start));
        fs::read_to_string(file.expect("a file").path()).expect("text")
    };
    terminal.wait("the end", |_| read("web-142").trim_end().ends_with("· Done"));
    assert!(read("web-142").contains("Mina Park wrote"));
}

#[test]
fn usage_and_months_are_told_in_the_inbox_and_in_the_shell() {
    let Some(terminal) = Terminal::open(120, 45) else { return };
    terminal.press(&["U"]);
    terminal.sees("By what it was for");
    terminal.sees("Checks     █");
    // Each part has a look of its own, for whoever does not see the colours.
    terminal.sees("Replies    ▓");
    terminal.press(&["Escape", ":", "r", "e", "c", "a", "p", "Enter"]);
    terminal.sees("came in");
    terminal.sees("Who needed you");
    terminal.press(&["h"]);
    terminal.sees("new tokens");
    terminal.press(&["Escape"]);

    let home = terminal.home();
    assert!(run(&home, &["usage"]).contains("new tokens, about $"));
    assert!(run(&home, &["recap"]).contains("came in\n"));
    assert!(run(&home, &["morning"]).contains("need"));
}

/// Runs a command of the app outside of the demo, with the settings in `home`.
fn run(home: &Path, args: &[&str]) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_couplet"));
    // Without a `PATH`, no real `claude` can answer.
    command.env("COUPLET_HOME", home).env("PATH", "").env_remove("COUPLET_PROFILE").args(args);
    let output = command.stdin(Stdio::null()).output().expect("couplet runs");
    [output.stdout, output.stderr].map(|it| String::from_utf8_lossy(&it).into_owned()).concat()
}

#[test]
fn every_profile_has_an_inbox_of_its_own() {
    let dir = tempfile::tempdir().expect("a folder");
    let home = dir.path();
    let says = run(home, &["-p", "desk", "list"]);
    assert!(says.contains("There is no profile `desk`"), "{says}");
    run(home, &["profile", "new", "desk"]);
    run(home, &["-p", "desk", "add", "Only here"]);
    assert!(run(home, &["list", "--profile", "desk"]).contains("Only here"));
    assert!(!run(home, &["list"]).contains("Only here"));
    let list = run(home, &["-p", "desk", "profile"]);
    assert!(list.contains("* desk") && list.contains("  (no profile)"), "{list}");
    assert!(run(home, &["profile", "new", "desk"]).contains("already"));

    // The shell can complete its name.
    let mut shell = Command::new(env!("CARGO_BIN_EXE_couplet"));
    shell.env("COUPLET_HOME", home).env("COMPLETE", "bash").env("_CLAP_COMPLETE_INDEX", "2");
    let output = shell.args(["--", "couplet", "-p", "de"]).output().expect("couplet runs");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "desk");
}

#[test]
fn the_first_start_asks_for_apps_and_prompts() {
    let Some(terminal) = Terminal::open(120, 50) else { return };
    let app = env!("CARGO_BIN_EXE_couplet");
    let home = terminal.dir.path().join("own");
    let programs = terminal.dir.path().join("programs");
    fs::create_dir(&programs).expect("a folder");
    let claude = programs.join("claude");
    fs::write(&claude, format!("#!/bin/sh\nexec '{app}' demo-claude -- \"$@\"\n")).expect("claude");
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).expect("executable");
    // A shell can set its own `PATH` when it starts, so this one comes last.
    let path = format!("PATH='{}':\"$PATH\"", programs.display());
    let start = format!("exec env {path} COUPLET_HOME='{}' '{app}'", home.display());
    let start = ["respawn-window", "-k", "-t", "demo:0", &start];
    terminal.tmux(&start);

    terminal.sees("Which apps should Couplet read?");
    // Whoever leaves is asked again, and nothing was written.
    terminal.press(&["Escape"]);
    terminal.ends();
    assert!(!home.join("config.toml").exists());

    terminal.tmux(&start);
    terminal.sees("[x] Slack");
    terminal.press(&["Down"]);
    terminal.sees("posts with slack_send_message, each time after you agree");
    terminal.press(&["Down", "Space"]);
    terminal.sees("[ ] Circleback");
    terminal.press(&["Enter"]);
    terminal.sees("What should Claude be told?");
    // The editor of this test writes other words.
    terminal.press(&["End", "Enter"]);
    terminal.sees("Written in the editor.");
    terminal.press(&["Home"]);
    terminal.sees("Your own words for session");
    terminal.press(&["Enter"]);
    terminal.sees("Press r and Claude reads");
    let settings = fs::read_to_string(home.join("config.toml")).expect("settings");
    assert!(settings.contains(r#"sources = ["clickup", "slack"]"#), "{settings}");
    let prompts = fs::read_dir(home.join("prompts")).expect("a folder").count();
    assert_eq!(prompts, 1, "a prompt that stays built in has no file");
}
