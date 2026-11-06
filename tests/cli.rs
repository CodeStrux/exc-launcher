//! End-to-end checks of the `exc` binary for the security-relevant paths:
//! config text carrying terminal escapes, the implicit-run typo guard, and
//! where `exc init` writes its file.

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

const CONTROL_CHARS: &str = "tests/fixtures/control_chars.toml";

fn no_raw_esc(bytes: &[u8]) -> bool {
    !bytes.contains(&0x1b)
}

#[test]
fn control_chars_in_config_are_rejected_without_echoing_them() {
    for args in [vec!["list", "--plain"], vec!["validate"], vec!["sysinfo", "--no-color"]] {
        let out = cargo_bin_cmd!("exc")
            .args(["--config", CONTROL_CHARS])
            .args(&args)
            .env("EXC_NO_NETWORK", "1")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(no_raw_esc(&out.stdout) && no_raw_esc(&out.stderr), "{args:?}: raw ESC on output");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(r"\u{1b}"), "{args:?}: {stderr}");
    }
}

#[test]
fn implicit_run_of_a_mistyped_subcommand_suggests_it() {
    cargo_bin_cmd!("exc")
        .args(["--config", "tests/fixtures/valid.toml", "lsit"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("did you mean `exc list`?"));
}

#[test]
fn validate_flags_single_quoted_secret() {
    cargo_bin_cmd!("exc")
        .args(["--config", "tests/fixtures/secret_in_single_quotes.toml", "validate"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("error[secret-in-single-quotes]"));
}

#[test]
fn visible_params_still_expand_into_the_script() {
    let dir = tempdir("visible");
    let cfg = dir.join("c.toml");
    std::fs::write(
        &cfg,
        "[[profiles]]\nname = \"p\"\n[[profiles.commands]]\nname = \"greet\"\ncommand = \"echo hello-{{who}}\"\n[[profiles.commands.params]]\nname = \"who\"\nprompt = \"Who\"\n",
    )
    .unwrap();
    cargo_bin_cmd!("exc")
        .arg("--config")
        .arg(&cfg)
        .args(["run", "greet"])
        .write_stdin("world\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("$ echo hello-world").and(predicate::str::contains("\nhello-world\n")));
}

/// An empty or relative `XDG_CONFIG_HOME` is ignored (falling back to
/// `$HOME/.config`), and the starter config is created owner-only.
#[test]
fn init_ignores_relative_xdg_and_writes_private_file() {
    let home = tempdir("init");
    for xdg in ["", "rel"] {
        let _ = std::fs::remove_dir_all(home.join(".config"));
        cargo_bin_cmd!("exc").current_dir(&home).env("HOME", &home).env("XDG_CONFIG_HOME", xdg).arg("init").assert().success();
        let path = home.join(".config/exc/config.toml");
        assert!(path.is_file(), "XDG_CONFIG_HOME={xdg:?}");
        assert!(!home.join("rel").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
    // A second init without --force refuses to overwrite.
    cargo_bin_cmd!("exc").env("HOME", &home).env_remove("XDG_CONFIG_HOME").arg("init").assert().code(1);
}

fn tempdir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("exc-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
