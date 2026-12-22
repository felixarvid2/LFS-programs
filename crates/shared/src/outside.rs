//! Other programs: the AI agent, web pages and the file manager.

use std::{
    env,
    ffi::{OsStr, OsString},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
};

use crate::words::tr;

/// The terminals the launcher and the notifications use
/// (agent/src/ai_agent/launcher_plugin.py in the LFS repository), in order.
const TERMINALS: [&[&str]; 5] =
    [&["cosmic-term", "-e"], &["foot"], &["alacritty", "-e"], &["kitty"], &["xterm", "-e"]];

/// Is there such a program?
pub fn exists(program: &str) -> bool {
    env::var_os("PATH").is_some_and(|dirs| env::split_paths(&dirs).any(|d| d.join(program).is_file()))
}

fn terminal() -> Option<Vec<OsString>> {
    if let Ok(custom) = env::var("AI_TERMINAL")
        && !custom.trim().is_empty()
    {
        return Some(custom.split_whitespace().map(Into::into).collect());
    }
    TERMINALS.iter().find(|t| exists(t[0])).map(|t| t.iter().map(Into::into).collect())
}

fn question_in(mut terminal: Vec<OsString>, question: &str) -> Vec<OsString> {
    terminal.extend(["ai", "-i", "--", question].map(Into::into));
    terminal
}

/// Is the agent's client installed?
pub fn has_agent() -> bool {
    exists("ai")
}

/// Open a terminal where the agent answers.
pub fn ask(question: &str) -> Result<(), String> {
    let terminal = terminal().ok_or_else(|| {
        tr("Hittar ingen terminal att fråga agenten i.", "Found no terminal to ask the agent in.").to_string()
    })?;
    start(&question_in(terminal, question))
}

/// Open a file, a directory or a web page in its usual program.
pub fn open(what: impl AsRef<OsStr>) -> Result<(), String> {
    start(&["xdg-open".into(), what.as_ref().to_owned()])
}

/// Start a program that lives on without this one.
pub fn start(argv: &[OsString]) -> Result<(), String> {
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(crate::files::home())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("{}: {e}", argv[0].to_string_lossy()))?;
    // Take care of its exit, so that it does not stay as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_is_one_argument_and_never_an_option() {
        let argv = question_in(vec!["foot".into()], "--help; rm x");
        assert_eq!(argv, ["foot", "ai", "-i", "--", "--help; rm x"]);
    }
}
