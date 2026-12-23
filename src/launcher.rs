//! Double-click launcher: starts the tracker in the background and opens the map.
//!
//! The launcher exits straight away, so double-clicking again always runs it again,
//! and it simply reopens the page if the tracker is still running.

use std::fs::File;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::map::IDENTITY;

/// Tried in order, in case another program is using one.
pub const PORTS: std::ops::RangeInclusive<u16> = 8080..=8089;

/// True when started with no command, as double-clicking does. On a Mac, only from the app bundle.
pub fn no_command() -> bool {
    let from_bundle =
        || std::env::current_exe().is_ok_and(|p| p.parent().is_some_and(|d| d.ends_with("Contents/MacOS")));
    std::env::args_os().len() == 1 && (!cfg!(target_os = "macos") || from_bundle())
}

pub fn launch(open_browser: bool) -> Result<()> {
    let result = running_port().map_or_else(start_server, Ok).and_then(|port| {
        let url = page_url(port);
        println!("{url}");
        if open_browser { show_page(&url) } else { Ok(()) }
    });
    if let Err(e) = &result
        && open_browser
    {
        show_error(&format!("{e:#}"));
    }
    result
}

fn show_page(url: &str) -> Result<()> {
    let mut opener = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/open")
    } else if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new("xdg-open")
    };
    let opened = opener.arg(url).status().is_ok_and(|s| s.success());
    if !opened {
        bail!("could not open your browser; go to {url} yourself");
    }
    Ok(())
}

/// For when nobody can see a terminal.
fn show_error(message: &str) {
    const TITLE: &str = "Plane and Ship Tracker could not start";
    if cfg!(target_os = "macos") {
        let script = format!("on run argv\ndisplay alert \"{TITLE}\" message (item 1 of argv)\nend run");
        let _ = Command::new("/usr/bin/osascript").args(["-e", &script, message]).status();
    } else if cfg!(windows) {
        // Windows closes our console as soon as we finish.
        eprintln!("{TITLE}\n\n{message}\n\nPress Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
    } else {
        let _ = Command::new("notify-send").args([TITLE, message]).status();
    }
}

/// Lets the server outlive the launcher.
#[cfg(unix)]
fn detach(command: &mut Command) {
    // macOS stops an app's process group when the app itself exits.
    std::os::unix::process::CommandExt::process_group(command, 0);
}

#[cfg(windows)]
fn detach(command: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
}

/// 127.0.0.1 rather than localhost, which could reach another program over IPv6.
pub fn page_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn running_port() -> Option<u16> {
    PORTS.into_iter().find(|&p| is_tracker(p, "/api/identity").unwrap_or(false))
}

/// The page of a tracker that is already running, without telling it to expect a visitor.
pub fn running_page() -> Option<String> {
    PORTS.into_iter().find(|&p| is_tracker(p, "/api/identity?check").unwrap_or(false)).map(page_url)
}

fn is_tracker(port: u16, path: &str) -> std::io::Result<bool> {
    let timeout = Duration::from_millis(500);
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout)?;
    s.set_read_timeout(Some(timeout))?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut reply = Vec::new();
    // Whatever arrived before an error or timeout is enough to decide.
    let _ = s.take(4096).read_to_end(&mut reply);
    Ok(String::from_utf8_lossy(&reply).ends_with(IDENTITY))
}

fn start_server() -> Result<u16> {
    let log_path = log_path()?;
    let log = File::create(&log_path).with_context(|| format!("could not write {}", log_path.display()))?;
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("serve").stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    detach(&mut command);
    let mut server = command.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Some(port) = running_port() {
            return Ok(port);
        }
        if server.try_wait()?.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = server.kill();
    let details = std::fs::read_to_string(&log_path).unwrap_or_default();
    bail!("{}\n\nLog: {}", details.trim(), log_path.display())
}

fn log_path() -> Result<PathBuf> {
    let folder = if cfg!(target_os = "macos") {
        dirs::home_dir().context("no home folder")?.join("Library/Logs")
    } else {
        dirs::data_local_dir().context("no folder for the log")?.join("plane-ship-tracker")
    };
    std::fs::create_dir_all(&folder)?;
    Ok(folder.join("Plane and Ship Tracker.log"))
}
