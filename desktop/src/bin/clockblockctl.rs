//! `clockblockctl`: talk to the daemon, and install it on macOS.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};
use clockblock_desktop::ipc::Client;
use clockblock_desktop::paths;
use serde_json::{Value, json};

#[derive(Parser)]
#[command(version, about = "Control clockblock: status, rules, bypass, install")]
struct Cli {
    /// Print raw JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Budgets, active rules, bypass, pending changes (default).
    Status,
    /// Why a site or app gets its level now.
    Explain {
        /// A site (`youtube.com`, `instagram.com/direct`, a URL works too) or,
        /// with --app, an app id.
        target: String,
        #[arg(long)]
        app: bool,
    },
    /// Apply a rules file (YAML or JSON). Tighter rules apply now; looser
    /// ones wait (24 h by default).
    Apply { file: PathBuf },
    /// What was in front, from when to when, on all your devices.
    Timeline {
        /// How many days back (0 = today).
        #[arg(default_value_t = 0)]
        days_ago: u16,
        /// Leave out what lasted less than this many seconds.
        #[arg(long, default_value_t = 60)]
        min_secs: u64,
        /// Only this device's: its name, or `this`.
        #[arg(long)]
        device: Option<String>,
    },
    /// Whether your devices share their timelines through the server.
    History {
        #[command(subcommand)]
        action: Option<HistoryAction>,
    },
    /// Print the current rules as a bundle.
    Export,
    /// Print a commented example rules file to start from.
    Example,
    /// List changes waiting for their delay.
    Pending,
    /// Withdraw a pending change.
    Cancel { id: i64 },
    /// Emergency bypass: everything (or some targets) allowed for a while.
    Bypass {
        /// Why (required, at least 10 characters by default).
        #[arg(long, short)]
        reason: Option<String>,
        /// How long (`15m`, `1h`); capped by settings.
        #[arg(long = "for")]
        duration: Option<String>,
        /// Only these domains.
        #[arg(long)]
        domain: Vec<String>,
        /// Only these apps.
        #[arg(long)]
        app: Vec<String>,
        /// End the current bypass.
        #[arg(long)]
        end: bool,
    },
    /// Test blocking without writing a rule: block (or pause, or warn)
    /// some sites or apps for a few minutes. Only ever stricter; ends on
    /// its own.
    Test {
        /// Domains (`example.com`).
        domain: Vec<String>,
        /// Apps (`com.apple.Calculator`).
        #[arg(long)]
        app: Vec<String>,
        /// A 10 s pause instead of a block.
        #[arg(long, conflicts_with = "warn")]
        pause: bool,
        /// Only a warning.
        #[arg(long)]
        warn: bool,
        /// How long (default 2m, at most 10m; 24h in dev mode).
        #[arg(long = "for")]
        duration: Option<String>,
        /// End the running test.
        #[arg(long)]
        end: bool,
    },
    /// Dev mode (alpha): changes apply at once, and the tools below work.
    /// `clockblockctl dev on`, `dev off`, or `dev` for its state.
    Dev {
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
    },
    /// Dev mode: apply a waiting change now.
    ApplyNow { id: i64 },
    /// Dev mode: put budgets' time back to zero for their current day or
    /// week (all budgets, or one). Screen time is kept.
    ResetUsage { rule: Option<String> },
    /// Join a clockblock server with an enrollment code from its operator
    /// (`clockblock-server device code <user>`). This device's rules
    /// go to the server and sync with your other devices.
    Enroll {
        /// The server's address (`https://cb.example.org`; plain
        /// `http://192.168.1.20:8080` in developer builds).
        url: String,
        /// The enrollment code (`ABCD-EFGH-JKLM`).
        code: String,
        /// This device's name (default: the computer's name).
        #[arg(long)]
        name: Option<String>,
    },
    /// Sync with the server now. `sync status` to see how it went,
    /// `sync leave` to stop syncing (the rules stay).
    Sync {
        #[command(subcommand)]
        action: Option<SyncAction>,
    },
    /// Apps that report results, such as Anki's cards, so that rules can give
    /// time for them.
    Apps {
        #[command(subcommand)]
        action: Option<AppsAction>,
    },
    /// Recent audit log entries.
    Log {
        #[arg(short, default_value_t = 20)]
        n: u32,
    },
    /// macOS: install the daemon, helper and browser host (LaunchAgents).
    Install {
        /// Directory with clockblockd and clockblock-nmh (default: next to
        /// this program).
        #[arg(long)]
        from: Option<PathBuf>,
        /// The helper app bundle to install (Clockblock.app).
        #[arg(long)]
        helper: Option<PathBuf>,
    },
    /// macOS: stop and remove what `install` set up (keeps your data).
    Uninstall,
}

#[derive(Subcommand)]
enum SyncAction {
    /// The server, the last sync, what waits to be sent.
    Status,
    /// Stop syncing: back to local rules only. They stay as they are.
    Leave {
        /// Don't ask.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum AppsAction {
    /// Let an app that asked report its results. Waits like a looser rule.
    Allow { source: String },
    /// Refuse or disconnect an app. What it earned stays.
    Remove { source: String },
}

#[derive(Subcommand)]
enum HistoryAction {
    /// Share the timeline between your devices. The server keeps what each
    /// of them recorded; whoever runs it can read that.
    Share {
        /// How long the server keeps it: a length like 90d or 2y, or
        /// `forever` (the default, if its admin allows that).
        #[arg(long)]
        keep: Option<String>,
        /// Send titles and page addresses too.
        #[arg(long, action = clap::ArgAction::Set, value_name = "BOOL")]
        titles: Option<bool>,
    },
    /// Each device keeps its own again. The server deletes what it has
    /// after a day.
    Off,
}

const EXAMPLE: &str = include_str!("../../examples/personal.yaml");
const EXTENSION_ID: &str = "clockblock@clockblock.invalid";
const NMH_NAME: &str = "org.clockblock.nmh";
const DAEMON_LABEL: &str = "org.clockblock.daemon";
const HELPER_LABEL: &str = "org.clockblock.helper";

fn main() -> ExitCode {
    let cli = Cli::parse();
    let cmd = cli.cmd.unwrap_or(Cmd::Status);
    let result = match cmd {
        Cmd::Example => {
            print!("{EXAMPLE}");
            Ok(())
        }
        Cmd::Install { from, helper } => install(from, helper),
        Cmd::Uninstall => uninstall(),
        other => with_daemon(other, cli.json),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clockblockctl: {e}");
            ExitCode::FAILURE
        }
    }
}

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn with_daemon(cmd: Cmd, raw: bool) -> Res<()> {
    let mut c = Client::connect(&paths::socket(), "clockblockctl").map_err(|e| {
        format!(
            "cannot reach the daemon at {} ({e}). Is it running? (clockblockctl install)",
            paths::socket().display()
        )
    })?;
    if matches!(
        cmd,
        Cmd::Enroll { .. } | Cmd::Sync { action: None } | Cmd::History { action: Some(_) }
    ) {
        // Up to a few server round trips.
        c.set_timeout(std::time::Duration::from_secs(90))?;
    }
    if let Cmd::Sync {
        action: Some(SyncAction::Leave { yes: false }),
    } = &cmd
    {
        let s = c.call("sync.status", json!({}))?;
        if s["enrolled"] != true {
            println!("This device is not enrolled.");
            return Ok(());
        }
        let server = s["server"].as_str().unwrap_or("the server");
        if c.call("history.status", json!({}))?["deletions_waiting"] == true {
            println!(
                "Something you deleted from the timeline has not reached {server} yet. If you leave \
                 now, it stays there and on your other devices."
            );
        }
        let answer = prompt(&format!(
            "Stop syncing with {server}? The rules stay here; joining again needs a new code. [y/N] "
        ))?;
        if !answer.eq_ignore_ascii_case("y") {
            return Ok(());
        }
    }
    if let Cmd::Enroll { url, code, name } = &cmd {
        let name = name.clone().unwrap_or_else(computer_name);
        let v = c.call(
            "sync.enroll",
            json!({ "url": url, "code": code, "name": name }),
        )?;
        let who = v["user_name"].as_str().filter(|n| !n.is_empty());
        println!(
            "Enrolled \"{name}\" on {}{}.",
            v["server"].as_str().unwrap_or(url),
            who.map(|w| format!(" as {w}")).unwrap_or_default()
        );
        // The first sync sends this device's rules.
        let r = c.call("sync.now", json!({}))?;
        print_sync(&r);
        // The account's user was asked on another device.
        if c.call("history.status", json!({}))?["sharing"] == true {
            println!(
                "Your devices share their timeline: this one's is sent too, with what it recorded \
                 before. To see or change that: clockblockctl history"
            );
        }
        return Ok(());
    }
    let (method, params) = match &cmd {
        Cmd::Status => ("status", json!({})),
        Cmd::Explain { target, app } => {
            let t = if *app {
                json!({ "kind": "app", "platform_id": target })
            } else {
                json!({ "kind": "domain", "host": host_of(target) })
            };
            ("explain", json!({ "target": t }))
        }
        Cmd::Apply { file } => {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            ("bundle.apply", json!({ "text": text }))
        }
        Cmd::Timeline {
            days_ago,
            min_secs,
            device,
        } => {
            let whose = match device.as_deref() {
                None => "all".to_owned(),
                Some(name) => device_id(&c.call("history.status", json!({}))?, name)?,
            };
            let mut params = json!({ "min_secs": min_secs, "device": whose });
            if *days_ago > 0 {
                let now = c.call("timeline.get", json!({ "min_secs": u32::MAX }))?;
                params["day"] = json!(now["today"].as_i64().unwrap_or(0) - i64::from(*days_ago));
            }
            ("timeline.get", params)
        }
        Cmd::History { action: None } => ("history.status", json!({})),
        Cmd::History {
            action: Some(HistoryAction::Share { keep, titles }),
        } => {
            let known = c.call("history.status", json!({}))?;
            // Shared before, then turned off: for ever again, not off.
            let again = known["detail"] == "off" && keep.is_none();
            let keep = keep.clone().or(again.then(|| "forever".to_owned()));
            (
                "history.configure",
                json!({ "detail": keep, "titles": titles }),
            )
        }
        Cmd::History {
            action: Some(HistoryAction::Off),
        } => ("history.configure", json!({ "detail": "off" })),
        Cmd::Apps { action: None } => ("progress.list", json!({})),
        Cmd::Apps {
            action: Some(AppsAction::Allow { source }),
        } => ("progress.approve", json!({ "source": source })),
        Cmd::Apps {
            action: Some(AppsAction::Remove { source }),
        } => ("progress.remove", json!({ "source": source })),
        Cmd::Export => ("bundle.export", json!({})),
        Cmd::Pending => ("pending.list", json!({})),
        Cmd::Cancel { id } => ("pending.cancel", json!({ "id": id })),
        Cmd::Bypass { end: true, .. } => ("bypass.end", json!({})),
        Cmd::Bypass {
            reason,
            duration,
            domain,
            app,
            ..
        } => {
            let reason = match reason {
                Some(r) => r.clone(),
                None => prompt("Reason for the bypass: ")?,
            };
            let mut targets: Vec<Value> = domain
                .iter()
                .map(|d| json!({ "kind": "domain", "host": host_of(d) }))
                .collect();
            targets.extend(
                app.iter()
                    .map(|a| json!({ "kind": "app", "platform_id": a })),
            );
            let targets = if targets.is_empty() {
                Value::Null
            } else {
                Value::Array(targets)
            };
            (
                "bypass.start",
                json!({ "reason": reason, "duration": duration, "targets": targets }),
            )
        }
        Cmd::Test { end: true, .. } => ("test.end", json!({})),
        Cmd::Test {
            domain,
            app,
            pause,
            warn,
            duration,
            ..
        } => {
            let mut targets: Vec<Value> = domain
                .iter()
                .map(|d| json!({ "kind": "domain", "host": host_of(d) }))
                .collect();
            targets.extend(
                app.iter()
                    .map(|a| json!({ "kind": "app", "platform_id": a })),
            );
            if targets.is_empty() {
                return Err(
                    "name a site (example.com) or an app (--app com.apple.Calculator)".into(),
                );
            }
            let level = if *pause {
                json!({ "friction": { "kind": "delay", "ms": 10_000 } })
            } else if *warn {
                json!("warn")
            } else {
                json!("block")
            };
            (
                "test.start",
                json!({ "targets": targets, "level": level, "duration": duration }),
            )
        }
        Cmd::Log { n } => ("audit.list", json!({ "limit": n })),
        Cmd::Dev { state: None } => ("dev.get", json!({})),
        Cmd::Dev { state: Some(s) } => ("dev.set", json!({ "on": s == "on" })),
        Cmd::ApplyNow { id } => ("pending.apply", json!({ "id": id })),
        Cmd::ResetUsage { rule } => ("usage.reset", json!({ "rule": rule })),
        Cmd::Sync { action: None } => ("sync.now", json!({})),
        Cmd::Sync {
            action: Some(SyncAction::Status),
        } => ("sync.status", json!({})),
        Cmd::Sync {
            action: Some(SyncAction::Leave { .. }),
        } => ("sync.leave", json!({})),
        Cmd::Example | Cmd::Install { .. } | Cmd::Uninstall | Cmd::Enroll { .. } => {
            unreachable!("handled before")
        }
    };
    let v = c.call(method, params)?;
    if raw {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    match cmd {
        Cmd::Status => print_status(&v),
        Cmd::Explain { .. } => print_explain(&v),
        Cmd::Apply { .. } => print_apply(&v),
        Cmd::Timeline { .. } => print_timeline(&v),
        Cmd::History { .. } => print_history(&v),
        Cmd::Apps { action: None } => {
            let all = v.as_array().cloned().unwrap_or_default();
            if all.is_empty() {
                println!("No app has asked to report results.");
            }
            all.iter().for_each(print_app);
        }
        Cmd::Apps {
            action: Some(AppsAction::Allow { .. }),
        } => print_app(&v),
        Cmd::Apps {
            action: Some(AppsAction::Remove { source }),
        } => println!("Removed {source}."),
        Cmd::Export => print!("{}", v["text"].as_str().unwrap_or("")),
        Cmd::Pending => print_pending(&v),
        Cmd::Cancel { id } => println!("Withdrawn: pending change #{id}."),
        Cmd::Dev { .. } => println!(
            "{}",
            match (v["available"] == true, v["on"] == true) {
                (false, _) => "This build has no dev mode.",
                (true, true) =>
                    "Dev mode is on: changes apply at once. Turn it off: clockblockctl dev off",
                (true, false) => "Dev mode is off.",
            }
        ),
        Cmd::ApplyNow { .. } => println!("Applied: {}", v["applied"].as_str().unwrap_or("")),
        Cmd::ResetUsage { .. } => {
            let n = v["reset"].as_array().map_or(0, |a| a.len());
            println!(
                "Usage reset for {n} budget{}.",
                if n == 1 { "" } else { "s" }
            );
        }
        Cmd::Bypass { end: true, .. } => println!(
            "{}",
            if v["ended"] == true {
                "Bypass ended."
            } else {
                "No bypass was active."
            }
        ),
        Cmd::Test { end: true, .. } => println!(
            "{}",
            if v["ended"] == true {
                "Test ended."
            } else {
                "No test was running."
            }
        ),
        Cmd::Test { .. } => println!(
            "Test: {} on {} for {}. Open one to see it enforced. End it: clockblockctl test --end",
            level(&v["level"]),
            target_list(&v["targets"]),
            left(v["left_secs"].as_u64().unwrap_or(0))
        ),
        Cmd::Bypass { .. } => {
            let starts = v["starts_in_secs"].as_u64().unwrap_or(0);
            if starts > 0 {
                println!(
                    "Bypass starts in {} and lasts {}.",
                    dur(starts),
                    dur(v["left_secs"].as_u64().unwrap_or(0))
                );
            } else {
                println!(
                    "Bypass active for {}. It is logged.",
                    dur(v["left_secs"].as_u64().unwrap_or(0))
                );
            }
        }
        Cmd::Log { .. } => {
            for e in v.as_array().into_iter().flatten() {
                let at = e["at_ms"].as_i64().unwrap_or(0);
                let when = chrono::DateTime::from_timestamp_millis(at)
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                println!(
                    "{when}  {:<18} {}",
                    e["kind"].as_str().unwrap_or(""),
                    e["detail"]
                );
            }
        }
        Cmd::Sync { action: None } => print_sync(&v),
        Cmd::Sync {
            action: Some(SyncAction::Status),
        } => print_sync_status(&v),
        Cmd::Sync {
            action: Some(SyncAction::Leave { .. }),
        } => println!("Left the server. The rules stay on this device, local only."),
        Cmd::Example | Cmd::Install { .. } | Cmd::Uninstall | Cmd::Enroll { .. } => {}
    }
    Ok(())
}

/// The name people know this computer by.
fn computer_name() -> String {
    let run = |cmd: &str, args: &[&str]| {
        Command::new(cmd)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    (if cfg!(target_os = "macos") {
        run("scutil", &["--get", "ComputerName"])
    } else {
        None
    })
    .or_else(|| run("hostname", &["-s"]))
    .unwrap_or_else(|| "computer".into())
}

fn print_sync(v: &Value) {
    if v.is_null() {
        println!("A sync is already under way: clockblockctl sync status");
        return;
    }
    let message = v["message"].as_str().unwrap_or("");
    match v["outcome"].as_str().unwrap_or("") {
        "synced" => {
            match v["joined"].as_str() {
                Some("import") => {
                    println!("Joined: this device's rules are now the server's (the first device).")
                }
                Some("merge") => println!(
                    "Joined: merged with the server's rules (everything either had; the stricter version of each)."
                ),
                _ => {}
            }
            let changed: Vec<&str> = v["changed"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if changed.is_empty() {
                println!("Synced: nothing new.");
            } else {
                println!("Synced. Changed here:");
                for c in changed {
                    println!("  {c}");
                }
            }
        }
        "offline" => println!(
            "Cannot reach the server ({message}). Changes stay queued and go out when it answers."
        ),
        "refused" => println!("{message}"),
        "join_required" => println!("The server asked for this device's rules: syncing again."),
        "revoked" => println!("{message}"),
        "inactive" => println!("The server refused: {message}"),
        _ => println!("Sync failed: {message}"),
    }
}

fn print_sync_status(v: &Value) {
    if v["enrolled"] != true {
        println!(
            "Not enrolled: rules stay on this device. Join a server: clockblockctl enroll <url> <code>"
        );
        return;
    }
    let s = |k: &str| v[k].as_str().unwrap_or("?");
    println!("Server:   {}", s("server"));
    println!("Account:  {}", s("user_name"));
    println!("Device:   {} ({})", s("device_name"), s("device_id"));
    let when = v["last_sync_ms"].as_i64().map_or("never".to_owned(), |ms| {
        let secs = (chrono::Utc::now().timestamp_millis() - ms).max(0) as u64 / 1000;
        format!("{} ago", dur(secs.max(1)))
    });
    println!(
        "Synced:   {when}{}",
        if v["joined"] == true {
            v["version"]
                .as_i64()
                .map(|n| format!(" (version {n})"))
                .unwrap_or_default()
        } else {
            " (not joined yet)".into()
        }
    );
    if let Some(n) = v["queued"].as_u64().filter(|n| *n > 0) {
        println!(
            "Queued:   {n} change{} to send",
            if n == 1 { "" } else { "s" }
        );
    }
    if let Some(u) = v["unreadable"].as_array().filter(|u| !u.is_empty()) {
        let names: Vec<&str> = u.iter().filter_map(Value::as_str).collect();
        println!(
            "Update clockblock here: this version can't read {}.",
            names.join(", ")
        );
    }
    if let Some(e) = v["last_error"].as_str() {
        println!("Problem:  {e}");
    }
}

fn prompt(q: &str) -> Res<String> {
    use std::io::Write;
    print!("{q}");
    std::io::stdout().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_owned())
}

/// `https://www.youtube.com/watch?v=x` → `www.youtube.com`.
/// `http://user@M.YouTube.com:8080/Shorts/?x` → `m.youtube.com/shorts`: a
/// host, with the path when there is one (a site section, ADR 0035).
fn host_of(s: &str) -> String {
    let s = s.trim();
    let s = s.split_once("://").map_or(s, |(_, rest)| rest);
    let (authority, rest) = s.split_at(s.find(['/', '?', '#']).unwrap_or(s.len()));
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host.split(':').next().unwrap_or(host);
    clockblock_model::target::normalize_site(&format!("{host}{rest}"))
}

/// Time left, rounded up to the minute.
fn left(secs: u64) -> String {
    dur(if secs >= 60 {
        secs.div_ceil(60) * 60
    } else {
        secs
    })
}

fn dur(secs: u64) -> String {
    let (h, m) = (secs / 3600, secs % 3600 / 60);
    match (h, m) {
        (0, 0) => format!("{secs}s"),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h{m:02}m"),
    }
}

fn level(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Object(o) if o.contains_key("friction") => {
            let f = &o["friction"];
            match f["kind"].as_str() {
                Some("delay") => {
                    format!("friction ({}s wait)", f["ms"].as_u64().unwrap_or(0) / 1000)
                }
                Some("type_phrase") => "friction (type a sentence)".into(),
                Some("scan") => match f["label"].as_str() {
                    Some(what) => format!("friction (scan: {what})"),
                    None => "friction (scan a code)".into(),
                },
                Some(k) => format!("friction ({k})"),
                None => "friction".into(),
            }
        }
        other => other.to_string(),
    }
}

fn print_pending_rows(rows: &Value) {
    for p in rows.as_array().into_iter().flatten() {
        println!(
            "  #{:<4} {}  — in {}",
            p["id"],
            p["summary"].as_str().unwrap_or(""),
            dur(p["effective_in_secs"].as_u64().unwrap_or(0))
        );
    }
}

fn print_status(v: &Value) {
    let focus = v["default_level"] != "allow";
    println!(
        "clockblock — state v{}{}{}",
        v["state_version"],
        if focus { ", focus mode on" } else { "" },
        if v["dev_mode"] == true {
            ", dev mode on"
        } else {
            ""
        }
    );
    let budgets = v["budgets"].as_array().cloned().unwrap_or_default();
    if budgets.is_empty() {
        println!("\nNo budgets. Start from: clockblockctl example > ~/clockblock.yaml");
    } else {
        println!("\nBudgets");
        for b in budgets {
            let videos = &b["videos"];
            let n = |k: &str| videos[k].as_u64().unwrap_or(0);
            let (used, limit, left) = if videos.is_null() {
                let left = b["left_secs"].as_u64();
                (
                    dur(b["used_secs"].as_u64().unwrap_or(0)),
                    dur(b["limit_secs"].as_u64().unwrap_or(0)),
                    left.map_or("no block".into(), |l| format!("{} left", dur(l))),
                )
            } else {
                (
                    n("used").to_string(),
                    n("limit").to_string(),
                    "videos".into(),
                )
            };
            let resets = if b["window"] == "visit" {
                "each time you open it".into()
            } else {
                format!(
                    "resets in {:<7}",
                    dur(b["resets_in_secs"].as_u64().unwrap_or(0))
                )
            };
            println!(
                "  {:<28} {used:>6} of {limit:<6} {left:<12} {resets} {}{}",
                b["name"].as_str().unwrap_or(""),
                level(&b["level"]),
                if b["counting"] == true {
                    "  ● counting"
                } else {
                    ""
                }
            );
            let elsewhere = b["elsewhere_secs"].as_u64().unwrap_or(0);
            if elsewhere >= 60 {
                println!("  {:<28} {:>6} of it on other devices", "", dur(elsewhere));
            }
            if n("elsewhere") > 0 {
                println!(
                    "  {:<28} {:>6} of them on other devices",
                    "",
                    n("elsewhere")
                );
            }
            for e in b["earning"].as_array().into_iter().flatten() {
                let n = |k: &str| e[k].as_u64().unwrap_or(0);
                let every = n("every").max(1);
                let toward = match e["unit"].as_str() {
                    Some(unit) => format!("{} of {every} {unit}", n("done") % every),
                    None => format!("{} of {}", dur(n("done") % every), dur(every)),
                };
                println!(
                    "  {:<28} {:>6} earned with {}, at most {} ({toward} toward the next {})",
                    "",
                    dur(n("earned_secs")),
                    e["name"].as_str().unwrap_or(""),
                    dur(n("at_most_secs")),
                    dur(n("gives_secs")),
                );
                if let Some(keep) = e["keep_secs"].as_u64() {
                    println!(
                        "  {:<28} {:>6} kept from before; {} stay for later, at most {}",
                        "",
                        dur(n("kept_secs")),
                        dur(n("later_secs")),
                        dur(keep),
                    );
                }
            }
        }
    }
    if let Some(active) = v["active"].as_array().filter(|a| !a.is_empty()) {
        println!("\nIn effect now");
        for a in active {
            println!(
                "  {} {} → {}",
                a["kind"].as_str().unwrap_or(""),
                a["name"].as_str().unwrap_or(""),
                level(&a["level"])
            );
        }
    }
    if let Some(b) = v["bypass"].as_object() {
        println!(
            "\nBypass: {} left — \"{}\" (end it: clockblockctl bypass --end)",
            dur(b["left_secs"].as_u64().unwrap_or(0)),
            b["reason"].as_str().unwrap_or("")
        );
    }
    if let Some(t) = v["test"].as_object() {
        println!(
            "\nTest: {} on {}, {} left (end it: clockblockctl test --end)",
            level(&t["level"]),
            target_list(&t["targets"]),
            left(t["left_secs"].as_u64().unwrap_or(0))
        );
    }
    if v["pending"].as_array().is_some_and(|p| !p.is_empty()) {
        println!("\nWaiting changes (withdraw: clockblockctl cancel <id>)");
        print_pending_rows(&v["pending"]);
    }
    let sources = v["sources"].as_array().cloned().unwrap_or_default();
    println!("\nSources");
    if sources.is_empty() {
        println!("  none connected (is the helper or the browser extension running?)");
    }
    for s in sources {
        println!(
            "  {:<10} {:<8} {:<16} {}{}",
            s["source"].as_str().unwrap_or(""),
            s["kind"].as_str().unwrap_or(""),
            s["state"].as_str().unwrap_or(""),
            target_list(&s["targets"]),
            if s["alive"] == true {
                String::new()
            } else {
                format!(
                    "  (silent for {})",
                    dur(s["seen_secs_ago"].as_u64().unwrap_or(0))
                )
            }
        );
    }
}

/// `example.com, com.apple.Calculator`.
fn target_list(v: &Value) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            t["host"]
                .as_str()
                .or(t["platform_id"].as_str())
                .unwrap_or("")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `this`, or the id of the device with this name.
fn device_id(status: &Value, name: &str) -> Res<String> {
    if name == "this" {
        return Ok(name.to_owned());
    }
    let devices = status["devices"].as_array().cloned().unwrap_or_default();
    let named = |d: &&Value| {
        d["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    };
    let mut found = devices.iter().filter(named);
    match (found.next(), found.next()) {
        (Some(d), None) => Ok(d["id"].as_str().unwrap_or_default().to_owned()),
        (Some(_), Some(_)) => Err(format!("two devices are called {name}").into()),
        (None, _) => {
            let names: Vec<_> = devices.iter().filter_map(|d| d["name"].as_str()).collect();
            Err(format!(
                "no device called {name}; there is: this{}",
                names.iter().map(|n| format!(", {n}")).collect::<String>()
            )
            .into())
        }
    }
}

fn print_history(v: &Value) {
    if v["supported"] != true {
        println!(
            "{}",
            if v["outdated"] == true {
                "The server is too old to share timelines: each device keeps its own."
            } else {
                "Not shared: this device is not enrolled, or has not synced yet."
            }
        );
        return;
    }
    let s = |k: &str| v[k].as_str().unwrap_or("?");
    if v["sharing"] == true {
        println!(
            "Shared between your devices, {} titles and addresses. The server keeps it: {}.",
            if v["titles"] == true && v["titles_allowed"] == true {
                "with"
            } else {
                "without"
            },
            s("detail")
        );
    } else if v["asks"] == true {
        println!("Not shared. The server can: clockblockctl history share");
    } else {
        println!("Not shared: each device keeps its own.");
    }
    if let Some(ms) = v["shortens_at_ms"].as_i64() {
        let when = chrono::DateTime::from_timestamp_millis(ms).map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%F %H:%M")
                .to_string()
        });
        println!(
            "The server deletes what is older at {}.",
            when.unwrap_or_default()
        );
    }
    for d in v["devices"].as_array().into_iter().flatten() {
        println!(
            "Also here: {} ({})",
            d["name"].as_str().unwrap_or("?"),
            d["platform"].as_str().unwrap_or("?")
        );
    }
    if v["waiting"] == true {
        println!("Some of this device's has not been sent yet.");
    }
    if let Some(e) = v["last_error"].as_str() {
        println!("Problem: {e}");
    }
}

fn print_timeline(v: &Value) {
    let time = |k: &Value| {
        chrono::DateTime::from_timestamp_millis(k.as_i64().unwrap_or(0))
            .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_default()
    };
    println!(
        "{}: {} in front",
        v["date"].as_str().unwrap_or(""),
        dur(v["secs"].as_u64().unwrap_or(0))
    );
    let devices = v["devices"].as_array().cloned().unwrap_or_default();
    let several = devices.len() > 1;
    if several {
        for d in devices.iter().filter(|d| d["secs"].as_u64() > Some(0)) {
            println!(
                "  {:>6}  {}",
                dur(d["secs"].as_u64().unwrap_or(0)),
                d["name"].as_str().unwrap_or("")
            );
        }
    }
    let blocks = v["blocks"].as_array().into_iter().flatten();
    let away = v["away"].as_array().into_iter().flatten();
    let mut rows: Vec<&Value> = blocks
        .filter(|b| b["covered"] != true)
        .chain(away)
        .collect();
    rows.sort_by_key(|b| b["start_ms"].as_i64());
    for b in rows {
        if let Some(reason) = b["reason"].as_str() {
            println!(
                "{}–{}  {:>6}  away: {}",
                time(&b["start_ms"]),
                time(&b["end_ms"]),
                dur(b["secs"].as_u64().unwrap_or(0)),
                match reason {
                    "no_input" => "no input",
                    "screen_off" => "screen off",
                    other => other,
                }
            );
            continue;
        }
        let t = &b["target"];
        let app = t["platform_id"].as_str().unwrap_or("");
        let on = devices.iter().find(|d| several && d["id"] == b["device"]);
        println!(
            "{}–{}  {:>6}  {}{}",
            time(&b["start_ms"]),
            time(&b["end_ms"]),
            dur(b["secs"].as_u64().unwrap_or(0)),
            t["host"]
                .as_str()
                .or(v["names"][app].as_str())
                .unwrap_or(app),
            on.and_then(|d| d["name"].as_str())
                .map(|n| format!("  ({n})"))
                .unwrap_or_default()
        );
        for l in b["lines"].as_array().into_iter().flatten().take(3) {
            let text = l["title"].as_str().or(l["url"].as_str()).unwrap_or("");
            println!(
                "             {:>6}    {text}",
                dur(l["secs"].as_u64().unwrap_or(0))
            );
        }
    }
    if let Some(n) = v["short_blocks"].as_u64().filter(|n| *n > 0) {
        let time = dur(v["short_secs"].as_u64().unwrap_or(0));
        println!("and {n} short visits, {time} in all (--min-secs 0 lists them)");
    }
}

fn print_explain(v: &Value) {
    let t = &v["target"];
    let name = t["host"]
        .as_str()
        .or(t["platform_id"].as_str())
        .unwrap_or("");
    println!(
        "{name}: {}{}",
        level(&v["level"]),
        if v["bypassed"] == true {
            " (bypassed now)"
        } else {
            ""
        }
    );
    if let Some(t) = v["test"].as_object() {
        println!(
            "  test: {} for {} more (clockblockctl test --end)",
            level(&t["level"]),
            left(t["left_secs"].as_u64().unwrap_or(0))
        );
    }
    let rules = v["rules"].as_array().cloned().unwrap_or_default();
    if rules.is_empty() {
        println!("  no rule applies");
    }
    let because: Vec<&str> = v["because"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["rule"].as_str())
        .collect();
    for r in &rules {
        let d = &r["detail"];
        let extra = match d["kind"].as_str() {
            Some("budget") => format!(
                " — {} of {} used, resets in {}",
                d["used"].as_str().unwrap_or(""),
                d["limit"].as_str().unwrap_or(""),
                dur(d["resets_in_secs"].as_u64().unwrap_or(0))
            ),
            Some("exception") => format!(" — exception, priority {}", d["priority"]),
            _ => String::new(),
        };
        let mark = if because.contains(&r["rule"].as_str().unwrap_or("")) {
            "→"
        } else {
            " "
        };
        println!(
            "  {mark} {} [{}]: {}{extra}",
            r["name"].as_str().unwrap_or(""),
            d["kind"].as_str().unwrap_or(""),
            level(&r["level"])
        );
    }
}

fn print_apply(v: &Value) {
    let applied = v["applied"].as_array().cloned().unwrap_or_default();
    if applied.is_empty() {
        println!("Nothing applied now.");
    } else {
        println!("Applied now:");
        for a in applied {
            println!("  {}", a["summary"].as_str().unwrap_or(""));
        }
    }
    for w in v["withdrawn"].as_array().into_iter().flatten() {
        println!(
            "Withdrawn (no longer asked for): {}",
            w.as_str().unwrap_or("")
        );
    }
    if v["pending"].as_array().is_some_and(|p| !p.is_empty()) {
        println!("Waiting (looser changes wait; withdraw with clockblockctl cancel <id>):");
        print_pending_rows(&v["pending"]);
    }
    println!("Unchanged: {}", v["unchanged"]);
}

fn local_time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map_or_else(String::new, |d| {
        d.with_timezone(&chrono::Local)
            .format("%d %b %H:%M")
            .to_string()
    })
}

fn print_app(a: &Value) {
    let source = a["source"].as_str().unwrap_or("");
    let state = match a["counts_from_ms"].as_i64() {
        None => format!("asks; allow it: clockblockctl apps allow {source}"),
        Some(ms) if ms > chrono::Local::now().timestamp_millis() => {
            format!("allowed, counts from {}", local_time(ms))
        }
        Some(_) => match a["last_ms"].as_i64() {
            Some(ms) => format!("allowed, last reported {}", local_time(ms)),
            None => "allowed, nothing reported yet".to_owned(),
        },
    };
    println!(
        "  {source:<12} {}: {}  {state}",
        a["name"].as_str().unwrap_or(""),
        a["unit"].as_str().unwrap_or("")
    );
}

fn print_pending(v: &Value) {
    if v.as_array().is_none_or(|a| a.is_empty()) {
        println!("No waiting changes.");
    } else {
        print_pending_rows(v);
    }
}

// ---- macOS install -------------------------------------------------------------

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn launch_agent(label: &str, program: &Path, log: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{label}</string>
    <key>ProgramArguments</key><array><string>{prog}</string></array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><true/>
    <key>ProcessType</key><string>Interactive</string>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>StandardErrorPath</key><string>{log}</string>
    <key>StandardOutPath</key><string>{log}</string>
</dict>
</plist>
"#,
        prog = xml_escape(&program.to_string_lossy()),
        log = xml_escape(&log.to_string_lossy()),
    )
}

fn uid() -> Res<String> {
    let out = Command::new("id").arg("-u").output()?;
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}

fn launchctl(args: &[&str]) -> bool {
    Command::new("launchctl")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Unloads the agent if loaded, waits until launchd has let it go, then
/// loads it again. `bootout` returns before the old process is gone, and
/// `bootstrap` fails (I/O error 5) until it is.
fn restart_agent(domain: &str, label: &str, plist: &str) -> Result<(), Box<dyn std::error::Error>> {
    let service = format!("{domain}/{label}");
    launchctl(&["bootout", &service]);
    for attempt in 0..20 {
        let loaded = launchctl(&["print", &service]);
        if !loaded && launchctl(&["bootstrap", domain, plist]) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250 + 50 * attempt));
    }
    Err(format!("launchctl bootstrap {plist} failed (is {label} still stopping?)").into())
}

fn nmh_dirs() -> Vec<PathBuf> {
    let support = home().join("Library/Application Support");
    vec![
        support.join("zen/NativeMessagingHosts"),
        support.join("Mozilla/NativeMessagingHosts"),
    ]
}

fn agents_dir() -> PathBuf {
    home().join("Library/LaunchAgents")
}

fn install(from: Option<PathBuf>, helper: Option<PathBuf>) -> Res<()> {
    if !cfg!(target_os = "macos") {
        return Err("install only supports macOS for now".into());
    }
    let from = match from {
        Some(f) => f,
        None => std::env::current_exe()?
            .parent()
            .ok_or("cannot find this program's directory")?
            .to_path_buf(),
    };
    let bin = paths::data_dir().join("bin");
    let logs = paths::log_dir();
    std::fs::create_dir_all(&bin)?;
    std::fs::create_dir_all(&logs)?;
    for name in ["clockblockd", "clockblock-nmh", "clockblockctl"] {
        let src = from.join(name);
        if !src.exists() {
            return Err(format!(
                "{} not found (build with cargo build --release)",
                src.display()
            )
            .into());
        }
        let dst = bin.join(name);
        let tmp = bin.join(format!(".{name}.new"));
        std::fs::copy(&src, &tmp)?;
        std::fs::rename(&tmp, &dst)?;
        println!("installed {}", dst.display());
    }

    let uid = uid()?;
    let domain = format!("gui/{uid}");
    let agents = agents_dir();
    std::fs::create_dir_all(&agents)?;

    let mut services = vec![(
        DAEMON_LABEL,
        bin.join("clockblockd"),
        logs.join("daemon.log"),
    )];
    if let Some(app) = helper {
        let name = app.file_name().ok_or("bad helper path")?;
        let dst = home().join("Applications").join(name);
        std::fs::create_dir_all(home().join("Applications"))?;
        if dst.exists() {
            std::fs::remove_dir_all(&dst)?;
        }
        let ok = Command::new("ditto")
            .arg(&app)
            .arg(&dst)
            .status()?
            .success();
        if !ok {
            return Err(format!("copying {} failed", app.display()).into());
        }
        println!("installed {}", dst.display());
        services.push((
            HELPER_LABEL,
            dst.join("Contents/MacOS/clockblock-helper"),
            logs.join("helper.log"),
        ));
    }

    for (label, program, log) in &services {
        let plist = agents.join(format!("{label}.plist"));
        std::fs::write(&plist, launch_agent(label, program, log))?;
        let p = plist.to_string_lossy().into_owned();
        restart_agent(&domain, label, &p)?;
        println!("started {label}");
    }

    let manifest = json!({
        "name": NMH_NAME,
        "description": "clockblock browser bridge",
        "path": bin.join("clockblock-nmh"),
        "type": "stdio",
        "allowed_extensions": [EXTENSION_ID],
    });
    for dir in nmh_dirs() {
        std::fs::create_dir_all(&dir)?;
        let f = dir.join(format!("{NMH_NAME}.json"));
        std::fs::write(&f, serde_json::to_string_pretty(&manifest)?)?;
        println!("registered browser host in {}", f.display());
    }
    println!(
        "\nDone. Next: clockblockctl example > ~/clockblock.yaml, edit it, then clockblockctl apply ~/clockblock.yaml"
    );
    Ok(())
}

fn uninstall() -> Res<()> {
    let domain = format!("gui/{}", uid()?);
    for label in [HELPER_LABEL, DAEMON_LABEL] {
        launchctl(&["bootout", &format!("{domain}/{label}")]);
        let plist = agents_dir().join(format!("{label}.plist"));
        if plist.exists() {
            std::fs::remove_file(&plist)?;
            println!("removed {}", plist.display());
        }
    }
    for dir in nmh_dirs() {
        let f = dir.join(format!("{NMH_NAME}.json"));
        if f.exists() {
            std::fs::remove_file(&f)?;
            println!("removed {}", f.display());
        }
    }
    println!(
        "Your rules and history stay in {}.",
        paths::data_dir().display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_from_urls() {
        assert_eq!(host_of("https://www.YouTube.com/?v=1"), "www.youtube.com");
        assert_eq!(host_of("bsky.app"), "bsky.app");
        assert_eq!(host_of("http://user@example.org:8080/"), "example.org");
        assert_eq!(
            host_of("https://www.Instagram.com/direct/t/1?x"),
            "www.instagram.com/direct/t/1"
        );
    }

    #[test]
    fn example_bundle_is_valid() {
        clockblock_core::engine::Engine::parse_bundle(EXAMPLE).unwrap();
    }

    #[test]
    fn durations() {
        assert_eq!(dur(59), "59s");
        assert_eq!(dur(3600), "1h");
        assert_eq!(dur(3900), "1h05m");
        assert_eq!(dur(1500), "25m");
    }
}
