#![deny(warnings)]

mod config;
mod detect;
mod fingerprint;
mod handle;
mod meta;

use anyhow::{bail, Context, Result};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;
use std::process::exit;

#[cfg(unix)]
mod sys_cfg {
    pub const MAIN_CMD: &str = "cargo-x";
    pub const SHELL_CMD: &str = "sh";
    pub const SHELL_ARG: &str = "-c";
}

#[cfg(windows)]
mod sys_cfg {
    pub const MAIN_CMD: &str = "cargo-x.exe";
    pub const SHELL_CMD: &str = "cmd.exe";
    pub const SHELL_ARG: &str = "/c";
}

#[cfg(not(any(unix, windows)))]
compile_error!("cargo-x currently supports Unix and Windows targets");

const HELP: &str = "\
cargo-x — run project-defined commands

USAGE:
    x                          List available commands
    x <COMMAND> [ARGS]...      Run a command (extra args are appended)
    x <COMMAND> -- [ARGS]...   Same, `--` separates x flags from args

OPTIONS:
    -l, --list             List available commands
    -s, --show <COMMAND>   Show the full definition of a command
    -n, --dry-run          Print the expanded command without running it
    -q, --quiet            Do not echo the command before running it
    -w, --watch            Re-run the command whenever project files change
        --no-auto          Disable zero-config command detection
        --init             Create an example x.toml in the current directory
        --completions <SH> Print a shell completion script (bash|zsh|fish)
    -V, --version          Print the version
    -h, --help             Print this help

CONFIG:
    Commands are read from these places; later ones win on key conflicts:
      0. auto-detected from the project itself (see below)
      1. ~/.x.toml
      2. [workspace.metadata.x] in the workspace Cargo.toml
      3. workspace root x.toml and root package metadata (from members)
      4. other x.toml files down to the current directory
      5. [package.metadata.x] in the current package Cargo.toml

DETECTION:
    Without any configuration, x still works:
      - cargo projects get build/test/check/clippy/fmt/doc/run/bench/...
      - existing project build files can supply tasks (see x --list)

    Simple:       test = \"cargo test --workspace\"
    Sequence:     ci = [\"lint\", \"test\"]
    Detailed:     [test]
                  cmd = [\"cargo\", \"test\", \"{{args}}\"]
                  desc = \"Run tests\"
                  env = { RUST_LOG = \"debug\" }
                  cwd = \"crates/core\"
                  confirm = true
                  deps = [\"build\"]        # run in parallel first, gate on success
                  cache = true            # skip when inputs are unchanged
                  inputs = [\"src\"]        # cache/watch fingerprint inputs
    Aliases:      [alias]
                  t = \"test\"
";

const INIT_TEMPLATE: &str = "\
# cargo-x command definitions.
# Docs: https://github.com/liuchong/cargo-x

lint = \"cargo clippy --workspace --all-targets -- -D warnings\"
test = \"cargo test --workspace --all-targets\"
build = \"cargo build --workspace --all-targets\"

# Run several commands in order, stop on first failure:
# ci = [\"lint\", \"test\"]

# Detailed form:
# [check-fast]
# cmd = [\"cargo\", \"check\", \"--locked\", \"{{args}}\"]
# cwd = \".\"
#
# [release]
# cmd = \"cargo build --release\"
# desc = \"Optimized build\"
# confirm = true

# Short aliases:
# [alias]
# t = \"test\"
";

const COMPLETIONS_BASH: &str = "\
# bash completion for cargo-x. Source this file or save it to your completion directory.
_x() {
    local cur=\"${COMP_WORDS[COMP_CWORD]}\"
    if [ \"$COMP_CWORD\" -eq 1 ]; then
        COMPREPLY=($(compgen -W \"$(x --comp-commands 2>&-)\" -- \"$cur\"))
    fi
}
complete -F _x x cargo-x
";

const COMPLETIONS_ZSH: &str = "\
#compdef x cargo-x
# zsh completion for cargo-x — save as _x in a directory on your $fpath
_x() {
    if (( CURRENT == 2 )); then
        local -a cmds
        cmds=(${(f)\"$(x --comp-commands 2>&-)\"})
        _describe 'command' cmds
    fi
}
compdef _x x cargo-x
";

const COMPLETIONS_FISH: &str = "\
# fish completion for cargo-x — save as ~/.config/fish/completions/x.fish
complete -c x -n '__fish_use_subcommand' -a '(x --comp-commands 2>&-)'
complete -c cargo-x -n '__fish_use_subcommand' -a '(x --comp-commands 2>&-)'
";

fn completions(shell: &str) -> Result<&'static str> {
    match shell {
        "bash" => Ok(COMPLETIONS_BASH),
        "zsh" => Ok(COMPLETIONS_ZSH),
        "fish" => Ok(COMPLETIONS_FISH),
        other => {
            bail!("unsupported shell `{other}` (expected bash, zsh, or fish)")
        }
    }
}

fn init() -> Result<()> {
    let path = Path::new("x.toml");
    if path.exists() {
        bail!("x.toml already exists in the current directory");
    }

    fs::write(path, INIT_TEMPLATE).context("failed to write x.toml")?;
    println!(
        "created x.toml — edit it, then run `x --list` to see your commands"
    );
    Ok(())
}

fn is_cargo_subcommand(executable: &OsStr) -> bool {
    let Some(name) = Path::new(executable).file_name().and_then(OsStr::to_str)
    else {
        return false;
    };
    #[cfg(unix)]
    return name == sys_cfg::MAIN_CMD;
    #[cfg(windows)]
    return name.eq_ignore_ascii_case(sys_cfg::MAIN_CMD)
        || name.eq_ignore_ascii_case("cargo-x");
}

/// Run the CLI using the process arguments, exiting with the task's status on failure.
pub fn start() -> Result<()> {
    let mut args = env::args_os();
    let executable = args.next();
    let mut args = args.peekable();
    // Cargo passes its external subcommand name before the remaining arguments.
    if executable.as_deref().is_some_and(is_cargo_subcommand)
        && args.peek().is_some_and(|arg| arg == "x")
    {
        args.next();
    }
    let code = run_os(args)?;
    if code != 0 {
        exit(code);
    }
    Ok(())
}

/// Run cargo-x with arguments after the executable name and return its exit code.
///
/// For a workspace entry point, pass `std::env::args_os().skip(1)` and exit
/// with the returned code. Task names and runner flags must be Unicode. A task
/// declared with a `cmd` array can receive platform-native argument strings.
pub fn run_os(args: impl IntoIterator<Item = OsString>) -> Result<i32> {
    enum Action {
        List,
        Show(String),
        CompCommands,
    }

    let mut args = args.into_iter();
    let mut opts = handle::Opts::default();
    let mut auto_detect = true;
    let mut action: Option<Action> = None;
    let cmd_name = loop {
        let Some(arg) = args.next() else { break None };
        match arg
            .to_str()
            .context("task names and cargo-x options must be Unicode")?
        {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(0);
            }
            "-V" | "--version" => {
                println!("cargo-x {}", env!("CARGO_PKG_VERSION"));
                return Ok(0);
            }
            "-l" | "--list" => {
                if action.is_some() {
                    bail!("conflicting display options");
                }
                action = Some(Action::List);
            }
            "-s" | "--show" => {
                if action.is_some() {
                    bail!("conflicting display options");
                }
                let name =
                    args.next().context("--show needs a command name")?;
                let name =
                    name.to_str().context("task names must be Unicode")?;
                action = Some(Action::Show(name.to_string()));
            }
            "--init" => {
                init()?;
                return Ok(0);
            }
            "--completions" => {
                let shell = args
                    .next()
                    .context("--completions needs a shell (bash|zsh|fish)")?;
                let shell =
                    shell.to_str().context("shell names must be Unicode")?;
                print!("{}", completions(shell)?);
                return Ok(0);
            }
            "--comp-commands" => {
                // Hidden flag used by shell completion scripts.
                if action.is_some() {
                    bail!("conflicting display options");
                }
                action = Some(Action::CompCommands);
            }
            "-n" | "--dry-run" => opts.dry_run = true,
            "-q" | "--quiet" => opts.quiet = true,
            "-w" | "--watch" => opts.watch = true,
            "--no-auto" => auto_detect = false,
            "--" => {
                if action.is_some() {
                    bail!("unexpected argument `--`");
                }
                break args.next();
            }
            name if name.starts_with('-') && name.len() > 1 => {
                bail!("unknown option `{name}`")
            }
            name => {
                if action.is_some() {
                    bail!("unexpected argument `{name}`");
                }
                break Some(arg);
            }
        }
    };

    // A leading `--` in the command args is a separator, not an argument.
    let mut args = args.peekable();
    if args.peek().is_some_and(|arg| arg == "--") {
        args.next();
    }

    let conf = config::get(auto_detect)?;
    match action {
        Some(Action::List) => Ok(handle::list(&conf)),
        Some(Action::Show(name)) => Ok(handle::show(&name, &conf)),
        Some(Action::CompCommands) => {
            handle::comp_commands(&conf);
            Ok(0)
        }
        None => match cmd_name {
            None => Ok(handle::list(&conf)),
            Some(name) => {
                let name =
                    name.to_str().context("task names must be Unicode")?;
                let cmd_args: Vec<_> = args.collect();
                Ok(handle::run(name, &cmd_args, &conf, &opts))
            }
        },
    }
}
