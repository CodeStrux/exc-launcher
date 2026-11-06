use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(
    name = "exc",
    version,
    about = "A fast, lightweight terminal menu launcher",
    long_about = "exc is a fast, lightweight menu launcher for your terminal: a searchable, \
keyboard-driven command picker configured entirely from a TOML file. Use it as an everyday \
command hub, or drop a project-local config next to a repo to give it its own menu of tasks \
(deployments, git housekeeping, cleanup, etc.).",
    after_help = "EXAMPLES:\n    \
exc                    Launch the interactive picker\n    \
exc deploy-staging     Run the \"deploy-staging\" command directly\n    \
exc list --plain       List every command name, one per line\n    \
exc init               Write a starter config if you don't have one yet\n    \
exc man > exc.1        Generate a man page (see `exc man --help`)\n    \
exc llm                Print the llms.txt URL and instructions for AI assistants\n    \
eval \"$(exc completions zsh)\"   Enable zsh tab completion (in ~/.zshrc)"
)]
pub struct Cli {
    /// Path to the config file (default: $XDG_CONFIG_HOME/exc/config.toml, or ~/.config/exc/config.toml)
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Start the picker on this profile instead of the first one in the config
    #[arg(long, global = true, value_name = "NAME")]
    pub profile: Option<String>,

    /// Built-in color palette to use, overriding [meta] theme in the config
    #[arg(long, global = true, value_name = "NAME")]
    pub theme: Option<String>,

    /// Disable all color output (equivalent to the NO_COLOR env var)
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Hide the system-info panel in the interactive picker
    #[arg(long, global = true)]
    pub no_sysinfo: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Set when `run` was inserted by the bare `exc <name>` shorthand rather
    /// than typed, so a mistyped subcommand can be caught (see
    /// [`suggest_subcommand`]).
    #[arg(skip)]
    pub implicit_run: bool,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Run a command by name directly (no interactive picker)
    Run {
        /// Command name (or a unique substring), or a numeric id from `exc list`
        name: String,
    },
    /// List commands non-interactively in the same adaptive grid as the picker
    List {
        /// Only list commands from this profile
        #[arg(long, value_name = "NAME")]
        profile: Option<String>,
        /// Print one command name per line instead of the numbered grid
        #[arg(long)]
        plain: bool,
    },
    /// Parse and lint the config file
    Validate {
        /// Treat warnings as failures (nonzero exit code)
        #[arg(long)]
        strict: bool,
        /// Output format for the validation report
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
    /// Print OS + hardware info
    Sysinfo,
    /// Write a starter config file at the resolved config path
    Init {
        /// Overwrite the config file if one already exists there
        #[arg(long)]
        force: bool,
    },
    /// Print a roff(7) man page for exc to stdout
    ///
    /// Typically piped straight into a man directory, e.g.:
    ///   exc man | sudo tee /usr/local/share/man/man1/exc.1 > /dev/null
    /// or viewed on the spot without installing it:
    ///   exc man | man -l -
    Man,
    /// Print the llms.txt URL and instructions for LLMs / coding agents
    ///
    /// With no flag, prints both. Paste the instructions into an AI assistant
    /// (Claude, Cursor, Copilot, ...) to have it build an exc config for your
    /// project from the llms.txt reference.
    Llm {
        /// Print only the GitHub URL of llms.txt
        #[arg(long, conflicts_with = "instructions")]
        url: bool,
        /// Print only the instructions for an LLM to use llms.txt
        #[arg(long)]
        instructions: bool,
    },
    /// Print a shell completion script to stdout
    ///
    /// The script completes subcommands and flags, plus the command and
    /// profile names defined in your config. Those names aren't baked into the
    /// script: they're read from the config file (honoring any --config on the
    /// line being completed) each time you press Tab, so config edits show up
    /// immediately. Load it from ~/.zshrc, after compinit:
    ///   eval "$(exc completions zsh)"
    /// or install it as an autoloaded completion function:
    ///   exc completions zsh > "${fpath[1]}/_exc"
    Completions {
        /// Shell to generate the completion script for
        #[arg(value_enum)]
        shell: Shell,
    },
    /// Print completion candidates read from the config (used by the
    /// script `exc completions` generates)
    #[command(name = "__complete", hide = true)]
    Complete {
        #[arg(value_enum)]
        kind: CompleteKind,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Shell {
    Zsh,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CompleteKind {
    Commands,
    Profiles,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

const KNOWN_SUBCOMMANDS: &[&str] = &[
    "run", "list", "validate", "sysinfo", "init", "man", "llm", "completions", "__complete", "help",
];
/// Global flags that consume a separate following token as their value
/// (space form, e.g. `--config path.toml`) — needed so the shorthand
/// detector below can skip past `--flag value` pairs without mistaking the
/// value for the shorthand's target. `--flag=value` (equals form) and
/// no-value flags like `--no-color` are single self-contained tokens and
/// don't need special-casing.
const VALUE_FLAGS: &[&str] = &["--config", "--profile", "--theme"];

/// Parse argv, supporting the bare `exc <name>` shorthand for `exc run
/// <name>` even when global flags (`--config`, `--profile`, `--theme`,
/// `--no-color`) precede it, e.g. `exc --config path.toml 5`. Tries a
/// normal parse first; if that fails, finds the first token that isn't a
/// global flag (or a global flag's value) or a known subcommand, and
/// retries with `run` inserted right before it. This preserves normal
/// --help/--version/error behavior otherwise.
pub fn parse_args() -> Cli {
    let raw: Vec<String> = std::env::args().collect();
    match Cli::try_parse_from(&raw) {
        Ok(cli) => cli,
        Err(e) => {
            if let Some(insert_at) = implicit_run_insertion_point(&raw) {
                let mut retry = raw.clone();
                retry.insert(insert_at, "run".to_string());
                if let Ok(mut cli) = Cli::try_parse_from(&retry) {
                    cli.implicit_run = true;
                    return cli;
                }
            }
            e.exit();
        }
    }
}

/// Scans past any leading global flags (and their values) to find the
/// index of the first remaining token; returns that index if the token
/// looks like an implicit-run target (not itself a flag, not a known
/// subcommand), so `run` can be inserted right before it.
fn implicit_run_insertion_point(raw: &[String]) -> Option<usize> {
    let mut i = 1;
    while i < raw.len() {
        let tok = raw[i].as_str();
        if VALUE_FLAGS.contains(&tok) {
            i += 2; // skip the flag and its separate value token
            continue;
        }
        if tok.starts_with('-') {
            i += 1; // a self-contained flag: --no-color, or --flag=value
            continue;
        }
        return if KNOWN_SUBCOMMANDS.contains(&tok) { None } else { Some(i) };
    }
    None
}

/// The visible subcommand `token` is most likely a typo of (`lsit` ->
/// `list`, `vaildate` -> `validate`), if any. Used to stop the `exc <name>`
/// shorthand from running a substring-matched config command instead. The
/// threshold is one edit for short subcommands and two for longer ones, with
/// a transposition counting as a single edit.
pub fn suggest_subcommand(token: &str) -> Option<&'static str> {
    KNOWN_SUBCOMMANDS
        .iter()
        .filter(|s| !s.starts_with("__"))
        .map(|s| (*s, edit_distance(token, s)))
        .filter(|(s, d)| *d > 0 && *d <= if s.len() <= 4 { 1 } else { 2 })
        .min_by_key(|(_, d)| *d)
        .map(|(s, _)| s)
}

/// Optimal string alignment distance (Levenshtein plus adjacent swaps).
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        std::iter::once("exc".to_string()).chain(v.iter().map(|s| s.to_string())).collect()
    }

    #[test]
    fn bare_id_at_front_gets_run_inserted() {
        assert_eq!(implicit_run_insertion_point(&args(&["73"])), Some(1));
    }

    #[test]
    fn bare_id_after_a_value_flag_still_gets_run_inserted() {
        assert_eq!(implicit_run_insertion_point(&args(&["--config", "c.toml", "73"])), Some(3));
    }

    #[test]
    fn bare_id_after_equals_form_flag_still_gets_run_inserted() {
        assert_eq!(implicit_run_insertion_point(&args(&["--config=c.toml", "73"])), Some(2));
    }

    #[test]
    fn bare_id_after_no_color_still_gets_run_inserted() {
        assert_eq!(implicit_run_insertion_point(&args(&["--no-color", "73"])), Some(2));
    }

    #[test]
    fn known_subcommand_is_left_alone() {
        assert_eq!(implicit_run_insertion_point(&args(&["--config", "c.toml", "list"])), None);
    }

    #[test]
    fn no_positional_token_at_all() {
        assert_eq!(implicit_run_insertion_point(&args(&["--no-color"])), None);
    }

    #[test]
    fn suggests_near_subcommands() {
        assert_eq!(suggest_subcommand("lsit"), Some("list"));
        assert_eq!(suggest_subcommand("vaildate"), Some("validate"));
        assert_eq!(suggest_subcommand("sysinf"), Some("sysinfo"));
        assert_eq!(suggest_subcommand("list"), None);
        assert_eq!(suggest_subcommand("deploy-staging"), None);
        // Two edits away from a short subcommand is a different word.
        assert_eq!(suggest_subcommand("test"), None);
    }
}
