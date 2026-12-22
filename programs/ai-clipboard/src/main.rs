//! ai-clipboard: what has been copied, to find it again.
//!
//!     ai-clipboard          the window (or closes it, if it is open)
//!     ai-clipboard watch    sees what is copied; started with the session
//!     ai-clipboard clear    forgets everything that is not pinned

mod app;
mod store;
mod watch;

use std::{
    fs,
    process::exit,
    time::{Duration, Instant},
};

use ai_shared::{files, outside};
use watch::Ask;

fn main() {
    if ai_shared::clip::held() {
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        None => window(),
        Some("watch") => watch::run(),
        Some("clear") => watch::ask(&Ask::Clear),
        _ => {
            eprintln!("usage: ai-clipboard [watch | clear]");
            exit(2);
        }
    };
    if let Err(e) = done {
        eprintln!("ai-clipboard: {e}");
        exit(1);
    }
}

fn window() -> Result<(), String> {
    let file = files::runtime_dir().ok_or("XDG_RUNTIME_DIR is not set")?.join("ai-clipboard.pid");
    // The same key closes it again.
    if let Some(pid) = fs::read_to_string(&file).ok().and_then(|s| s.trim().parse::<i32>().ok())
        && is_me(pid)
    {
        let _ = fs::remove_file(&file);
        // SAFETY: only a signal to a process that was just seen to be this program.
        unsafe { libc::kill(pid, libc::SIGTERM) };
        return Ok(());
    }
    files::write(&file, std::process::id().to_string().as_bytes(), 0o600).map_err(|e| e.to_string())?;
    start_watch();
    let done = app::run();
    let _ = fs::remove_file(&file);
    done
}

/// Is this process one of this program's windows?
fn is_me(pid: i32) -> bool {
    let exe = |p: &str| fs::read_link(format!("/proc/{p}/exe")).ok();
    exe(&pid.to_string()).is_some_and(|e| Some(e) == exe("self"))
}

/// The session starts it, but the first time somebody looks it may not be there.
fn start_watch() {
    if watch::ask(&Ask::Hello).is_ok() {
        return;
    }
    let Ok(me) = std::env::current_exe() else { return };
    if outside::start(&[me.into_os_string(), "watch".into()]).is_err() {
        return;
    }
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(1) && watch::ask(&Ask::Hello).is_err() {
        std::thread::sleep(Duration::from_millis(20));
    }
}
