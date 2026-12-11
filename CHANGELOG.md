# Changelog

## 0.9.2

### Fixed

- **The picker opens immediately, even on a cold start.** The info panel
  collected its data before the first frame, and on macOS that included
  running `system_profiler` for the GPU name. When its files had dropped
  out of the page cache (after the Mac sat idle), the first `exc` took 1-2 s
  to appear. Now:
  - the GPU name is read from the IORegistry instead of `system_profiler`;
  - only memory and the CPU list are loaded, instead of every process,
    network and disk (on macOS the process count comes from
    `proc_listallpids`);
  - disk usage comes from a single `statfs`/`statvfs` on `/` instead of
    checking every mounted volume, which could stall on network or
    cloud-storage mounts;
  - `hw.model` is read with `sysctlbyname` instead of running `sysctl`.

## 0.9.0

### Changed (user-visible)

- **Secret params no longer appear in the command text.** A `secret = true`
  placeholder now expands to `${EXC_SECRET_<name>}`, and the value is passed
  only in the environment of the `sh -c` process. It no longer shows in the
  `$ ...` line exc prints before running, or in `ps` / `/proc/<pid>/cmdline`.
  - Secret placeholders must not be inside single quotes, where `${...}`
    doesn't expand: write `printf '%s' "{{token}}"`, not `'{{token}}'`.
    `exc validate` reports this as `secret-in-single-quotes`.
  - A secret param's name must be a valid env-var name
    (`[A-Za-z_][A-Za-z0-9_]*`); otherwise `exc validate` reports
    `invalid-secret-name` and exc refuses to run the command.
  - Child processes inherit `EXC_SECRET_<name>`.
- Placeholders are expanded in a single pass, so a value that contains
  `{{other}}` is no longer expanded again.
- Configs whose displayed text (names, labels, descriptions, prompts,
  defaults, `[meta] title`) contains control or bidi-override characters
  are rejected with exit code 2. Text printed from a config or from a helper
  program is shown with control characters escaped.
- `exc <name>` that is a near miss of a subcommand (`exc lsit`) now fails
  with "did you mean `exc list`?" instead of running a substring-matched
  command. `exc run <name>` is unchanged.
- An empty or relative `XDG_CONFIG_HOME` is ignored, and with no home
  directory exc errors instead of using the current directory.
- New validation codes: `duplicate-param`, `invalid-secret-name`,
  `secret-in-single-quotes`.
- New `exc llm` subcommand, which prints the llms.txt URL and instructions
  for AI assistants.

### Security hardening

- `exc init` and the first-run prompt create the config file with mode
  0600 and don't follow a symlink at the target (unless `--force`).
- `theme_file` must be a regular file and is read up to 64 KiB.
- The public-IP lookup (plain HTTP to `api.ipify.org`) reads at most 4 KiB
  under a 5 s deadline. Set `EXC_NO_NETWORK=1` to turn it off.
- Package-manager and hardware helpers run by absolute path. Package
  checks are killed after 60 s.
- macOS power-source values are type-checked before they're read, and
  Windows CPU and time-zone arithmetic saturates instead of overflowing.
- The release workflow pins every action to a commit SHA, uses
  least-privilege permissions, and attests build provenance.
- Shipped examples: dropped `gpg --trust-model always`, and replaced the
  `curl | python3 -` speed test with a plain download measurement.
