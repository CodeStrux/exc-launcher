use std::io::{self, Write};

use anyhow::{bail, Result};
use crossterm::{cursor, execute, terminal};

use crate::config::{build_invocation, is_valid_env_name, CommandEntry, ParamValues};
use crate::sanitize::term_safe;

fn announce(id: usize, cmd: &CommandEntry, script: &str) -> Result<()> {
    let mut stdout = io::stdout();
    let _ = execute!(stdout, terminal::Clear(terminal::ClearType::All), cursor::MoveTo(0, 0));
    println!("Running [{id}] {}", term_safe(&cmd.name));
    println!("$ {}", term_safe(script));
    stdout.flush()?;
    Ok(())
}

/// Expand the template and build the `sh -c` invocation. Secret values only
/// travel in the child's environment (`/proc/<pid>/environ` is owner-only,
/// unlike the world-readable argv), never in the script text that is
/// announced and passed as an argument.
fn prepare(cmd: &CommandEntry, values: &ParamValues) -> Result<(String, std::process::Command)> {
    if let Some(bad) = cmd.params.iter().find(|p| p.secret && !is_valid_env_name(&p.name)) {
        bail!(
            "secret param name {:?} in command {:?} is not a valid environment variable name (use [A-Za-z_][A-Za-z0-9_]*)",
            bad.name,
            cmd.name
        );
    }
    let (script, envs) = build_invocation(&cmd.command, values);
    let mut c = std::process::Command::new("sh");
    c.arg("-c").arg(&script);
    for (k, v) in &envs {
        c.env(k, v);
    }
    Ok((script, c))
}

/// Clear the screen, print what's about to run (with its global id, e.g.
/// `Running [12] disk-usage`), expand `{{param}}` placeholders, and hand off
/// to `sh -c`.
///
/// On Unix this replaces the `exc` process image outright (`execve`, like
/// the shell `exec` builtin) instead of forking and waiting on a child: the
/// command becomes the foreground process directly, `exc` no longer exists
/// as its parent, and the command's own exit code becomes the exit code of
/// the whole `exc` invocation. This matters for anything long-lived or
/// interactive (an `ssh` session, `docker attach`, etc.), which would
/// otherwise stay wrapped under a lingering `exc` parent for as long as it
/// runs.
#[cfg(unix)]
pub fn run_command(id: usize, cmd: &CommandEntry, values: &ParamValues) -> Result<i32> {
    use std::os::unix::process::CommandExt;

    let (script, mut command) = prepare(cmd, values)?;
    announce(id, cmd, &script)?;

    // `exec` only returns if it failed to replace the process at all (e.g.
    // no `sh` on $PATH); on success control never comes back here.
    let err = command.exec();
    Err(err.into())
}

#[cfg(not(unix))]
pub fn run_command(id: usize, cmd: &CommandEntry, values: &ParamValues) -> Result<i32> {
    let (script, mut command) = prepare(cmd, values)?;
    announce(id, cmd, &script)?;

    let status = command.status()?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Param;

    fn entry(command: &str, secret_name: &str) -> CommandEntry {
        CommandEntry {
            name: "t".to_string(),
            description: String::new(),
            command: command.to_string(),
            params: vec![Param {
                name: secret_name.to_string(),
                prompt: "Token".to_string(),
                default: None,
                secret: true,
            }],
        }
    }

    #[test]
    fn prepare_keeps_secret_out_of_argv() {
        let mut values = ParamValues::default();
        values.secret.insert("tok".to_string(), "DUMMY".to_string());
        let (script, command) = prepare(&entry("echo \"{{tok}}\"", "tok"), &values).unwrap();
        assert_eq!(script, "echo \"${EXC_SECRET_tok}\"");
        assert!(command.get_args().all(|a| !a.to_string_lossy().contains("DUMMY")));
        let envs: Vec<_> = command.get_envs().collect();
        assert_eq!(envs, vec![(std::ffi::OsStr::new("EXC_SECRET_tok"), Some(std::ffi::OsStr::new("DUMMY")))]);
    }

    #[test]
    fn prepare_refuses_invalid_secret_name() {
        let mut values = ParamValues::default();
        values.secret.insert("tök".to_string(), "x".to_string());
        assert!(prepare(&entry("echo {{tök}}", "tök"), &values).is_err());
    }
}
