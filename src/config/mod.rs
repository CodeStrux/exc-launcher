pub mod validate;

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::Deserialize;

use crate::error::ConfigError;
use crate::theme::CustomTheme;

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Meta {
    #[serde(default)]
    pub title: Option<String>,
    /// Built-in palette name: default | dark | mono.
    #[serde(default)]
    pub theme: Option<String>,
    /// Path to an external file defining a custom `[theme]`-shaped palette
    /// (same fields as the inline `[theme]` table below), resolved relative
    /// to the config file's directory unless absolute or `~`-prefixed.
    /// Ignored when an inline `[theme]` table is also present.
    #[serde(default)]
    pub theme_file: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Param {
    pub name: String,
    pub prompt: String,
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default)]
    pub secret: bool,
}

#[derive(Debug, Deserialize, Clone)]
pub struct CommandEntry {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub command: String,
    #[serde(default)]
    pub params: Vec<Param>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub commands: Vec<CommandEntry>,
}

impl Profile {
    pub fn display_label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Config {
    #[serde(default)]
    pub meta: Meta,
    /// Optional inline custom palette; takes precedence over `[meta]
    /// theme_file` when both are present.
    #[serde(default)]
    pub theme: Option<CustomTheme>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

impl Config {
    /// All commands across all profiles, paired with the owning profile.
    pub fn all_commands(&self) -> Vec<(&Profile, &CommandEntry)> {
        self.profiles
            .iter()
            .flat_map(|p| p.commands.iter().map(move |c| (p, c)))
            .collect()
    }

    /// Resolve a command by exact name, globally unique across profiles.
    pub fn find_command(&self, name: &str) -> Option<(&Profile, &CommandEntry)> {
        self.all_commands().into_iter().find(|(_, c)| c.name == name)
    }

    pub fn find_profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    /// 1-based global id of the command with this (globally unique) name.
    pub fn global_id_of_name(&self, name: &str) -> Option<usize> {
        self.all_commands().iter().position(|(_, c)| c.name == name).map(|i| i + 1)
    }

    /// Resolve a 1-based global command number — stable across profiles, so
    /// "#5" always means the same command no matter which profile is
    /// currently shown or listed. Numbering runs continuously across
    /// profiles in config-file order (profile 0's commands are 1..=n0,
    /// profile 1's continue at n0+1, etc.) rather than restarting at 1 for
    /// each profile.
    pub fn resolve_global_id(&self, id: usize) -> Option<(&Profile, &CommandEntry)> {
        let (pi, li) = locate_global_id(&self.profiles, id)?;
        Some((&self.profiles[pi], &self.profiles[pi].commands[li]))
    }
}

/// 1-based global id of the command at `profiles[profile_idx].commands[local_idx]`.
pub fn global_id_of(profiles: &[Profile], profile_idx: usize, local_idx: usize) -> usize {
    let base: usize = profiles[..profile_idx].iter().map(|p| p.commands.len()).sum();
    base + local_idx + 1
}

/// Locate `(profile_idx, local_idx)` for a 1-based global id, searching
/// across all profiles in order. Returns `None` if `id` is 0 or past the
/// last command.
pub fn locate_global_id(profiles: &[Profile], id: usize) -> Option<(usize, usize)> {
    let mut remaining = id.checked_sub(1)?;
    for (pi, p) in profiles.iter().enumerate() {
        if remaining < p.commands.len() {
            return Some((pi, remaining));
        }
        remaining -= p.commands.len();
    }
    None
}

pub fn default_config_path() -> Result<PathBuf, ConfigError> {
    config_path_from(std::env::var_os("XDG_CONFIG_HOME"), dirs::home_dir()).ok_or(ConfigError::NoConfigDir)
}

/// `$XDG_CONFIG_HOME/exc/config.toml`, else `$HOME/.config/exc/config.toml`.
/// Per the XDG spec an empty or relative `XDG_CONFIG_HOME` is ignored; with
/// no usable home directory either there is no default (rather than one
/// relative to whatever the current directory happens to be).
fn config_path_from(xdg: Option<OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(xdg) = xdg.map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(xdg.join("exc/config.toml"));
    }
    home.filter(|h| h.is_absolute()).map(|h| h.join(".config/exc/config.toml"))
}

pub fn load_config(path: &Path) -> Result<Config, ConfigError> {
    if !path.exists() {
        return Err(ConfigError::NotFound(path.to_path_buf()));
    }
    let raw = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let config: Config = toml::from_str(&raw).map_err(|source| ConfigError::Parse {
        path: path.to_path_buf(),
        source: Box::new(source),
    })?;
    if let Some((field, value)) = first_unsafe_display_field(&config) {
        return Err(ConfigError::Invalid {
            path: path.to_path_buf(),
            field,
            detail: format!("contains a control or bidi-override character: {value:?}"),
        });
    }
    Ok(config)
}

/// The first text field that gets printed to the terminal (names, labels,
/// descriptions, prompts, defaults, the `[meta]` title) holding a control
/// character or a bidi override, which could inject terminal escape
/// sequences or disguise what's shown. `command` itself isn't checked here:
/// it may legitimately contain such characters, and it's escaped when
/// announced instead.
fn first_unsafe_display_field(cfg: &Config) -> Option<(String, String)> {
    let unsafe_text = |s: &str| s.chars().any(|c| c.is_control() || crate::sanitize::is_bidi_control(c));
    let mut fields: Vec<(String, &str)> = Vec::new();
    if let Some(title) = &cfg.meta.title {
        fields.push(("[meta] title".to_string(), title));
    }
    for (pi, p) in cfg.profiles.iter().enumerate() {
        let at = format!("profiles[{pi}]");
        fields.push((format!("{at}.name"), &p.name));
        if let Some(label) = &p.label {
            fields.push((format!("{at}.label"), label));
        }
        if let Some(desc) = &p.description {
            fields.push((format!("{at}.description"), desc));
        }
        for (ci, c) in p.commands.iter().enumerate() {
            let at = format!("{at}.commands[{ci}]");
            fields.push((format!("{at}.name"), &c.name));
            fields.push((format!("{at}.description"), &c.description));
            for (ki, param) in c.params.iter().enumerate() {
                let at = format!("{at}.params[{ki}]");
                fields.push((format!("{at}.name"), &param.name));
                fields.push((format!("{at}.prompt"), &param.prompt));
                if let Some(default) = &param.default {
                    fields.push((format!("{at}.default"), default));
                }
            }
        }
    }
    fields.into_iter().find(|(_, v)| unsafe_text(v)).map(|(f, v)| (f, v.to_string()))
}

/// Matches a `{{name}}` placeholder; group 1 is the param name.
pub(crate) fn placeholder_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{(\w+)\}\}").expect("static regex is valid"));
    &RE
}

/// Prefix of the environment variable a `secret = true` param's value is
/// passed through: `{{token}}` becomes `${EXC_SECRET_token}` in the script.
pub const SECRET_ENV_PREFIX: &str = "EXC_SECRET_";

/// Whether `name` can be used as a POSIX environment variable name
/// (`^[A-Za-z_][A-Za-z0-9_]*$`), as a secret param's name must be.
pub fn is_valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Values collected for a command's params, split by the param's `secret`
/// flag so secret values can be kept out of the script text.
#[derive(Debug, Default, Clone)]
pub struct ParamValues {
    pub visible: HashMap<String, String>,
    pub secret: HashMap<String, String>,
}

/// Expand `{{param}}` placeholders in `template` in a single pass over the
/// original text, so a value that itself contains `{{other}}` is never
/// re-expanded. Visible values are spliced in as-is (unquoted, by design);
/// secret ones become an `${EXC_SECRET_<name>}` reference instead, and their
/// values are returned as the environment to run the script with, so they
/// never appear in the announced command line or in the `sh -c` argv.
/// Unknown placeholders are left untouched.
pub fn build_invocation(template: &str, v: &ParamValues) -> (String, Vec<(String, String)>) {
    let script = placeholder_regex()
        .replace_all(template, |caps: &Captures| {
            let name = &caps[1];
            if v.secret.contains_key(name) {
                format!("${{{SECRET_ENV_PREFIX}{name}}}")
            } else if let Some(value) = v.visible.get(name) {
                value.clone()
            } else {
                caps[0].to_string()
            }
        })
        .into_owned();
    let mut envs: Vec<(String, String)> =
        v.secret.iter().map(|(k, val)| (format!("{SECRET_ENV_PREFIX}{k}"), val.clone())).collect();
    envs.sort();
    (script, envs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_config() {
        let raw = std::fs::read_to_string("tests/fixtures/valid.toml").unwrap();
        let cfg: Config = toml::from_str(&raw).expect("valid config should parse");
        assert_eq!(cfg.profiles.len(), 2);
        assert!(cfg.find_command("cert-check-online").is_some());
    }

    #[test]
    fn broken_syntax_reports_line_col() {
        let raw = std::fs::read_to_string("tests/fixtures/broken_syntax.toml").unwrap();
        let err = toml::from_str::<Config>(&raw).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("line"), "error should mention a line number: {msg}");
    }

    #[test]
    fn default_path_ignores_empty_or_relative_xdg() {
        let home = Some(PathBuf::from("/home/u"));
        for xdg in ["", "rel"] {
            let path = config_path_from(Some(xdg.into()), home.clone()).unwrap();
            assert!(path.is_absolute(), "XDG_CONFIG_HOME={xdg:?} gave {path:?}");
            assert_eq!(path, PathBuf::from("/home/u/.config/exc/config.toml"));
        }
        assert_eq!(
            config_path_from(Some("/x".into()), home).unwrap(),
            PathBuf::from("/x/exc/config.toml")
        );
        assert_eq!(config_path_from(Some("rel".into()), None), None);
        assert!(default_config_path().map_or(true, |p| p.is_absolute()));
    }

    #[test]
    fn load_rejects_control_characters_in_display_fields() {
        let err = load_config(Path::new("tests/fixtures/control_chars.toml")).unwrap_err();
        let msg = err.to_string();
        assert!(matches!(err, ConfigError::Invalid { .. }));
        assert!(!msg.contains('\u{1b}'), "message must not carry a raw ESC: {msg:?}");
        assert!(msg.contains("\\u{1b}"), "{msg}");
    }

    #[test]
    fn load_allows_control_characters_in_command() {
        let dir = std::env::temp_dir().join(format!("exc-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cmd_ctrl.toml");
        std::fs::write(&path, "[[profiles]]\nname = \"p\"\n[[profiles.commands]]\nname = \"c\"\ncommand = \"printf '\\u001B[1m'\"\n").unwrap();
        assert!(load_config(&path).is_ok());
        std::fs::remove_file(&path).unwrap();
    }

    fn values(visible: &[(&str, &str)], secret: &[(&str, &str)]) -> ParamValues {
        let map = |kv: &[(&str, &str)]| kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        ParamValues { visible: map(visible), secret: map(secret) }
    }

    #[test]
    fn build_invocation_replaces_visible_placeholders() {
        let v = values(&[("domain", "example.com")], &[]);
        let (script, envs) = build_invocation("openssl s_client -connect {{domain}}:443", &v);
        assert_eq!(script, "openssl s_client -connect example.com:443");
        assert!(envs.is_empty());
    }

    #[test]
    fn build_invocation_leaves_unresolved_placeholders_untouched() {
        let (script, _) = build_invocation("echo {{missing}}", &ParamValues::default());
        assert_eq!(script, "echo {{missing}}");
    }

    #[test]
    fn build_invocation_passes_secrets_by_env_reference_only() {
        let v = values(&[("host", "api.example.com")], &[("token", "s3cr3t")]);
        let (script, envs) = build_invocation("curl -H \"Bearer {{token}}\" {{host}}", &v);
        assert_eq!(script, "curl -H \"Bearer ${EXC_SECRET_token}\" api.example.com");
        assert!(!script.contains("s3cr3t"));
        assert_eq!(envs, vec![("EXC_SECRET_token".to_string(), "s3cr3t".to_string())]);
    }

    #[test]
    fn build_invocation_is_single_pass() {
        // A visible value that looks like a placeholder must not be expanded
        // again, least of all into a secret's value or env reference.
        let v = values(&[("a", "{{b}}"), ("b", "B")], &[("token", "s3cr3t")]);
        assert_eq!(build_invocation("{{a}} {{b}}", &v).0, "{{b}} B");
        let v = values(&[("a", "{{token}}")], &[("token", "s3cr3t")]);
        assert_eq!(build_invocation("echo {{a}}", &v).0, "echo {{token}}");
    }

    #[test]
    fn env_name_rules() {
        for ok in ["token", "_x", "API_TOKEN_2"] {
            assert!(is_valid_env_name(ok), "{ok}");
        }
        for bad in ["", "2fa", "tök", "a-b"] {
            assert!(!is_valid_env_name(bad), "{bad}");
        }
    }

    /// Regression coverage for the example config shipped at the repo root:
    /// guards against TOML-escaping mistakes in its trickiest entries
    /// (nested quotes, backslashes, `;`-chains) surviving a round trip.
    #[test]
    fn example_config_preserves_tricky_commands() {
        let raw = std::fs::read_to_string("config.toml").unwrap();
        let cfg: Config = toml::from_str(&raw).expect("example config should parse");

        let cmd = |name: &str| cfg.find_command(name).unwrap().1.command.clone();

        assert_eq!(
            cmd("git-clean-branches"),
            "git fetch --prune; git branch --merged main | grep -v '\\*\\|main'"
        );
        assert_eq!(cmd("gen-password"), "openssl rand -base64 {{length}} | tr -d '\\n'; echo");
        assert_eq!(
            cmd("gpg-decrypt"),
            r#"file=$(fzf --query '.gpg'); [ -z "$file" ] && echo "No file selected" >&2 || gpg --output "${file%.gpg}" --decrypt "$file""#
        );
        assert!(cmd("gen-hex-secret").contains(r#"require('crypto').randomBytes(32).toString('hex')"#));
    }

    #[test]
    fn global_ids_are_continuous_and_unambiguous_across_profiles() {
        let raw = std::fs::read_to_string("config.toml").unwrap();
        let cfg: Config = toml::from_str(&raw).unwrap();

        // #1 is the first command of the first profile.
        let (p1, c1) = cfg.resolve_global_id(1).unwrap();
        assert_eq!(p1.name, "system");
        assert_eq!(c1.name, "disk-usage");

        // The first command of the second profile continues numbering
        // right after the last command of the first, not back at #1.
        let system_len = cfg.profiles[0].commands.len();
        let (p2, c2) = cfg.resolve_global_id(system_len + 1).unwrap();
        assert_eq!(p2.name, "git");
        assert_eq!(c2.name, cfg.profiles[1].commands[0].name);

        // Out of range and zero both resolve to nothing.
        assert!(cfg.resolve_global_id(0).is_none());
        assert!(cfg.resolve_global_id(cfg.all_commands().len() + 1).is_none());
    }

    #[test]
    fn global_id_of_and_locate_global_id_round_trip() {
        let raw = std::fs::read_to_string("config.toml").unwrap();
        let cfg: Config = toml::from_str(&raw).unwrap();

        for (expected_id, (_, _)) in cfg.all_commands().into_iter().enumerate() {
            let expected_id = expected_id + 1;
            let (pi, li) = locate_global_id(&cfg.profiles, expected_id).unwrap();
            assert_eq!(global_id_of(&cfg.profiles, pi, li), expected_id);
        }
    }
}
