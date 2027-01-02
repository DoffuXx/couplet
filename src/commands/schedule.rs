//! `couplet morning` and `couplet schedule`: one check and the brief, every morning, by the
//! timer that the system already has. Nothing of Couplet has to keep running for it.

use std::fmt::{self, Write as _};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use jiff::civil::Time;
use jiff::{Timestamp, ZonedDateTime};

use crate::claude::Cancel;
use crate::cli::{Days, ScheduleArgs};
use crate::clock;
use crate::engine::{self, Trigger, brief_of_now, notify};
use crate::error::{Error, Result};
use crate::paths::{PROFILE_VARIABLE, Paths};
use crate::process::end_signals;
use crate::workspace::Workspace;

/// Where the result of the last morning is kept.
const LAST: &str = "check:morning";

/// How long the system's own tools may take.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// Reads the apps, prints the brief and shows it as a notification.
pub fn run_morning(workspace: &Workspace) -> Result<()> {
    let cancel = Cancel::on(end_signals()?);
    let checked = engine::check(workspace, Trigger::Morning, &cancel, &mut |_| {});
    let (found, problem) = match &checked {
        Ok(report) => (report.summary(), report.problem().map(ToOwned::to_owned)),
        Err(error) => ("It failed".into(), Some(error.to_string())),
    };
    let result = problem.as_ref().map_or(found.clone(), |problem| format!("{found}. {problem}"));
    workspace.store.remember(LAST, &format!("{} {result}", Timestamp::now()))?;
    // Also after a check that failed: what is known already is still worth a look.
    super::brief(workspace)?;
    if workspace.config.notify {
        let brief = brief_of_now(workspace, &ZonedDateTime::now())?;
        let names: Vec<_> = brief.asks.iter().map(|ask| ask.name.as_str()).collect();
        let problem = problem.as_ref().map(|problem| format!("The check failed: {problem}"));
        let body: Vec<_> = problem.as_deref().into_iter().chain(names).collect();
        notify(&brief.title, &body.join("\n"));
    }
    problem.map_or(Ok(()), |problem| Err(Error::other(problem)))
}

/// Turns the timer on or off, or says what is set and what came of it.
pub fn schedule(workspace: &Workspace, args: &ScheduleArgs) -> Result<()> {
    let timer = Timer::new(&workspace.paths)?;
    let command = workspace.paths.command();
    match args.at.as_deref() {
        None if timer.when().is_none() => println!(
            "Nothing is scheduled. `{command} schedule 08:30` checks your apps every morning, and \
             `{command} schedule 08:30 weekdays` from Monday to Friday"
        ),
        None => {
            for line in schedule_lines(workspace, &ZonedDateTime::now()) {
                println!("{line}");
            }
            println!("`{command} schedule off` ends it");
        }
        Some("off") => {
            let was_on = timer.when().is_some();
            timer.turn_off()?;
            println!("{}", if was_on { "It is off" } else { "Nothing was scheduled" });
        }
        Some(time) => {
            let when = When { time: read_time(time)?, days: args.days.unwrap_or_default() };
            timer.turn_on(when)?;
            println!("{when}, Couplet checks your apps once and shows your brief");
            println!("It is in {}", timer.files()[0].0.display());
            if workspace.connectors.is_empty() {
                println!("! No app is on yet, so it has nothing to read. Run: {command} init");
            }
        }
    }
    Ok(())
}

/// When the morning check is, and what the last one found. Empty without a timer.
pub fn schedule_lines(workspace: &Workspace, now: &ZonedDateTime) -> Vec<String> {
    let Some(when) = Timer::new(&workspace.paths).ok().and_then(|timer| timer.when()) else {
        return Vec::new();
    };
    let last = workspace.store.setting(LAST).ok().flatten().and_then(|last| {
        let (at, result) = last.split_once(' ')?;
        Some(format!("Last time, {}: {result}", clock::moment(at.parse().ok()?, now)))
    });
    vec![
        format!("{when}, it checks by the timer of this computer"),
        last.unwrap_or_else(|| "It did not run yet".into()),
    ]
}

/// When the timer goes off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct When {
    time: Time,
    days: Days,
}

impl When {
    /// The moment as systemd writes it. The file for macOS has it in a comment.
    fn mark(self) -> String {
        let days = if self.days == Days::Weekdays { WEEKDAYS } else { "" };
        format!("{days}{TIME_MARK}{}", self.time.strftime("%H:%M"))
    }
}

impl fmt::Display for When {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let days = if self.days == Days::Weekdays { "Monday to Friday" } else { "Every day" };
        write!(out, "{days} at {}", self.time.strftime("%H:%M"))
    }
}

/// Reads `8:30`, `08:30` or `8`.
fn read_time(text: &str) -> Result<Time> {
    let (hour, minute) = text.split_once(':').unwrap_or((text, "0"));
    hour.parse()
        .ok()
        .zip(minute.parse().ok())
        .and_then(|(hour, minute)| Time::new(hour, minute, 0, 0).ok())
        .ok_or_else(|| Error::other(format!("`{text}` is no time. Write it like 08:30, or off")))
}

/// The timer of the system, for one profile.
struct Timer {
    is_mac: bool,
    /// `couplet-morning`, with the profile behind it.
    name: String,
    folder: PathBuf,
    program: PathBuf,
    profile: Option<String>,
    /// Where `claude` is found. A timer starts with a much shorter list than a shell.
    path: String,
}

impl Timer {
    fn new(paths: &Paths) -> Result<Self> {
        let dirs = directories::BaseDirs::new()
            .ok_or_else(|| Error::other("there is no home folder for the timer"))?;
        let is_mac = cfg!(target_os = "macos");
        let folder = if is_mac {
            dirs.home_dir().join("Library/LaunchAgents")
        } else {
            dirs.config_dir().join("systemd/user")
        };
        let profile = paths.profile.clone();
        let name = profile.as_ref().map_or_else(
            || "couplet-morning".into(),
            |profile| format!("couplet-morning-{profile}"),
        );
        let path = std::env::var("PATH").unwrap_or_default();
        Ok(Self { is_mac, name, folder, program: std::env::current_exe()?, profile, path })
    }

    /// What is set.
    fn when(&self) -> Option<When> {
        let text = fs::read_to_string(&self.files()[0].0).ok()?;
        let line = text.lines().find(|line| line.contains(TIME_MARK))?;
        let time = read_time(line.split_once(TIME_MARK)?.1.get(..5)?).ok()?;
        let days = if line.contains(WEEKDAYS) { Days::Weekdays } else { Days::Every };
        Some(When { time, days })
    }

    /// The files of the timer. The first one has the time.
    fn files(&self) -> Vec<(PathBuf, String)> {
        self.files_for(When { time: Time::midnight(), days: Days::Every })
    }

    fn files_for(&self, when: When) -> Vec<(PathBuf, String)> {
        let file = |end: &str| self.folder.join(format!("{}.{end}", self.name));
        if self.is_mac {
            return vec![(self.folder.join(format!("{}.plist", self.label())), self.plist(when))];
        }
        vec![(file("timer"), timer_unit(when)), (file("service"), self.service_unit())]
    }

    /// The name that launchd knows it by.
    fn label(&self) -> String {
        format!("com.github.doffuxx.{}", self.name)
    }

    fn service_unit(&self) -> String {
        // In a unit, `%` starts a placeholder, and quotes keep a space in a path together.
        let quote = |text: &str| {
            format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%"))
        };
        let profile = self.profile.as_ref().map(|profile| {
            format!("Environment={}\n", quote(&format!("{PROFILE_VARIABLE}={profile}")))
        });
        format!(
            "[Unit]\nDescription=Couplet checks your apps and shows your brief\n\n\
             [Service]\nType=oneshot\nEnvironment={}\n{}ExecStart={} morning\n",
            quote(&format!("PATH={}", self.path)),
            profile.unwrap_or_default(),
            quote(&self.program.display().to_string()).replace('$', "$$"),
        )
    }

    fn plist(&self, when: When) -> String {
        let (hour, minute) = (when.time.hour(), when.time.minute());
        let at = |day: &str| {
            format!(
                "<dict>{day}<key>Hour</key><integer>{hour}</integer>\
                 <key>Minute</key><integer>{minute}</integer></dict>"
            )
        };
        let starts = match when.days {
            Days::Every => at(""),
            Days::Weekdays => {
                let day = |day| at(&format!("<key>Weekday</key><integer>{day}</integer>"));
                format!("<array>{}</array>", (1..=5).map(day).collect::<String>())
            }
        };
        let escape =
            |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let mut variables = vec![("PATH", self.path.as_str())];
        variables.extend(self.profile.as_deref().map(|profile| (PROFILE_VARIABLE, profile)));
        let mut environment = String::new();
        for (key, value) in variables {
            let _ = write!(environment, "<key>{key}</key><string>{}</string>", escape(value));
        }
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- {mark} -->
<plist version="1.0"><dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key>
  <array><string>{program}</string><string>morning</string></array>
  <key>EnvironmentVariables</key><dict>{environment}</dict>
  <key>StartCalendarInterval</key>
  {starts}
</dict></plist>
"#,
            mark = when.mark(),
            label = escape(&self.label()),
            program = escape(&self.program.display().to_string()),
        )
    }

    fn turn_on(&self, when: When) -> Result<()> {
        fs::create_dir_all(&self.folder)?;
        for (file, text) in self.files_for(when) {
            fs::write(file, text)?;
        }
        let timer = format!("{}.timer", self.name);
        let result = if self.is_mac {
            // It may be loaded with another time.
            let _ = self.launchctl("bootout");
            self.launchctl("bootstrap")
        } else {
            run("systemctl", &["--user", "daemon-reload"])
                .and_then(|()| run("systemctl", &["--user", "enable", &timer]))
                // A timer that runs already keeps its old time without this.
                .and_then(|()| run("systemctl", &["--user", "restart", &timer]))
        };
        result.map_err(|error| {
            self.remove_files();
            let (hour, minute) = (when.time.hour(), when.time.minute());
            let days = if when.days == Days::Weekdays { "1-5" } else { "*" };
            let program = self.program.display();
            let profile = self.profile.as_ref().map(|it| format!(" -p {it}")).unwrap_or_default();
            Error::other(format!(
                "the timer of this system can't be used ({error}). With cron, `crontab -e` and \
                 this line do the same: {minute} {hour} * * {days} {program}{profile} morning"
            ))
        })
    }

    fn turn_off(&self) -> Result<()> {
        if self.when().is_some() {
            if self.is_mac {
                let _ = self.launchctl("bootout");
            } else {
                run("systemctl", &["--user", "disable", "--now", &format!("{}.timer", self.name)])?;
            }
        }
        self.remove_files();
        Ok(())
    }

    fn launchctl(&self, does: &str) -> Result<()> {
        let id = Command::new("id").arg("-u").output()?;
        let domain = format!("gui/{}", String::from_utf8_lossy(&id.stdout).trim());
        let file = self.files()[0].0.display().to_string();
        run("launchctl", &[does, &domain, &file])
    }

    fn remove_files(&self) {
        for (file, _) in self.files() {
            let _ = fs::remove_file(file);
        }
    }
}

/// What stands in front of the time in both kinds of files.
const TIME_MARK: &str = "*-*-* ";
/// And in front of that, when it is not for every day.
const WEEKDAYS: &str = "Mon..Fri ";

fn timer_unit(when: When) -> String {
    // Persistent: a laptop that slept at that time does it when it wakes up.
    format!(
        "[Unit]\nDescription=Couplet every morning\n\n\
         [Timer]\nOnCalendar={}:00\nPersistent=true\n\n\
         [Install]\nWantedBy=timers.target\n",
        when.mark()
    )
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    let output = crate::process::output_within(Command::new(program).args(args), PATIENCE)
        .map_err(|error| Error::other(format!("{program}: {error}")))?;
    if output.status.success() {
        return Ok(());
    }
    let reason = crate::text::single_line(&String::from_utf8_lossy(&output.stderr));
    Err(Error::other(format!("{program}: {reason}")))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn timer(folder: &Path, is_mac: bool) -> Timer {
        Timer {
            is_mac,
            name: "couplet-morning-client".into(),
            folder: folder.into(),
            program: "/opt/my tools/couplet".into(),
            profile: Some("client".into()),
            path: "/a&b:/usr/bin".into(),
        }
    }

    #[test]
    fn the_time_is_found_again_in_its_own_file() {
        let dir = tempfile::tempdir().expect("dir");
        for is_mac in [false, true] {
            let timer = timer(dir.path(), is_mac);
            assert_eq!(timer.when(), None);
            for days in [Days::Every, Days::Weekdays] {
                let when = When { time: read_time("8:30").expect("time"), days };
                for (file, text) in timer.files_for(when) {
                    fs::write(file, text).expect("file");
                }
                assert_eq!(timer.when(), Some(when));
            }
            timer.remove_files();
            assert_eq!(fs::read_dir(dir.path()).expect("dir").count(), 0);
        }
    }

    #[test]
    fn a_timer_knows_the_program_the_profile_and_where_claude_is() {
        let unit = timer(Path::new("/x"), false).service_unit();
        assert!(unit.contains("ExecStart=\"/opt/my tools/couplet\" morning\n"), "{unit}");
        assert!(unit.contains("Environment=\"COUPLET_PROFILE=client\"\n"), "{unit}");
        let time = read_time("8").expect("time");
        let plist = timer(Path::new("/x"), true).plist(When { time, days: Days::Weekdays });
        assert!(plist.contains("<string>/a&amp;b:/usr/bin</string>"), "{plist}");
        assert!(plist.contains("<key>Hour</key><integer>8</integer>"), "{plist}");
        assert_eq!(plist.matches("<key>Weekday</key>").count(), 5, "{plist}");
    }

    #[test]
    fn a_time_is_read_or_refused() {
        assert_eq!(read_time("17:05").expect("time").minute(), 5);
        for wrong in ["25:00", "8:61", "morning", ""] {
            assert!(read_time(wrong).is_err(), "{wrong}");
        }
    }
}
