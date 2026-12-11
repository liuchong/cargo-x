use super::config::{Command, CommandKind, Xconf, ARGS_PLACEHOLDER};
use super::fingerprint;
use super::sys_cfg::{SHELL_ARG, SHELL_CMD};
use std::collections::hash_map::DefaultHasher;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcCommand, ExitStatus};
use std::time::Duration;

const MAX_ALIAS_DEPTH: usize = 8;
const WATCH_POLL_MS: u64 = 500;

#[derive(Debug, Default, Clone, Copy)]
pub struct Opts {
    pub dry_run: bool,
    pub quiet: bool,
    pub watch: bool,
}

/// Follow alias chains until a real command name is found.
fn resolve<'a>(mut name: &'a str, conf: &'a Xconf) -> Result<&'a str, String> {
    for _ in 0..MAX_ALIAS_DEPTH {
        match conf.aliases.get(name) {
            Some(alias) => name = alias.target.as_str(),
            None => return Ok(name),
        }
    }
    Err(format!("alias chain too long (cycle?) at `{name}`"))
}

#[cfg(unix)]
fn shell_escape(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_string();
    }
    if arg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-._/:@=+%,".contains(c))
    {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

#[cfg(windows)]
fn shell_escape(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".to_string();
    }
    if arg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-._/:@=+%,".contains(c))
    {
        arg.to_string()
    } else {
        format!("\"{}\"", arg.replace('"', "\\\""))
    }
}

/// Substitute `{{args}}` if present, otherwise append extra args.
pub fn interpolate(tpl: &str, args: &[String]) -> String {
    let joined = args
        .iter()
        .map(|arg| shell_escape(arg))
        .collect::<Vec<_>>()
        .join(" ");

    if tpl.contains(ARGS_PLACEHOLDER) {
        tpl.replace(ARGS_PLACEHOLDER, &joined)
    } else if joined.is_empty() {
        tpl.to_string()
    } else {
        format!("{tpl} {joined}")
    }
}

fn expand_args(template: &[String], args: &[OsString]) -> Vec<OsString> {
    let mut expanded = Vec::new();
    let mut inserted = false;
    for item in template {
        if item == ARGS_PLACEHOLDER {
            expanded.extend_from_slice(args);
            inserted = true;
        } else {
            expanded.push(item.into());
        }
    }
    if !inserted {
        expanded.extend_from_slice(args);
    }
    expanded
}

#[derive(Hash)]
enum Invocation<'a> {
    Shell(String),
    Exec {
        program: &'a str,
        args: Vec<OsString>,
    },
}

impl Invocation<'_> {
    fn display(&self) -> String {
        match self {
            Self::Shell(cmd) => cmd.clone(),
            Self::Exec { program, args } => {
                let argv: Vec<_> =
                    std::iter::once(std::ffi::OsStr::new(program))
                        .chain(args.iter().map(OsString::as_os_str))
                        .collect();
                format!("{argv:?}")
            }
        }
    }
}

fn truncate(text: &str, max: usize) -> String {
    let text = text.replace('\n', " ");
    if text.chars().count() <= max {
        text
    } else {
        let cut: String = text.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

pub fn list(conf: &Xconf) -> i32 {
    if conf.is_empty() {
        println!("no commands defined");
        println!();
        println!("define commands in ~/.x.toml, ./x.toml, or [package.metadata.x] in Cargo.toml,");
        println!("or run `x --init` to create an example x.toml");
        return 0;
    }

    let width = conf
        .commands
        .keys()
        .chain(conf.aliases.keys())
        .map(|key| key.chars().count())
        .max()
        .unwrap_or(0);

    println!("available commands:");
    for (name, command) in &conf.commands {
        let detail = match &command.desc {
            Some(desc) => desc.clone(),
            None => match &command.kind {
                CommandKind::Shell(cmd) => truncate(cmd, 60),
                CommandKind::Exec { program, args } => {
                    if args.is_empty() {
                        truncate(program, 60)
                    } else {
                        truncate(&format!("{program} {}", args.join(" ")), 60)
                    }
                }
                CommandKind::Seq(seq) => format!("seq: {}", seq.join(", ")),
            },
        };
        println!("  {name:<width$}  {detail}  ({})", command.source);
    }
    for (name, alias) in &conf.aliases {
        println!("  {name:<width$}  -> {}  ({})", alias.target, alias.source);
    }
    0
}

pub fn show(name: &str, conf: &Xconf) -> i32 {
    let name = match resolve(name, conf) {
        Ok(name) => name,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };

    let Some(command) = conf.commands.get(name) else {
        eprintln!("no such command <{name}>");
        return 1;
    };

    println!("name:    {name}");
    println!("source:  {}", command.source);
    if let Some(desc) = &command.desc {
        println!("desc:    {desc}");
    }
    match &command.kind {
        CommandKind::Shell(cmd) => println!("cmd:     {cmd}"),
        CommandKind::Exec { program, args } => {
            let argv: Vec<_> = std::iter::once(program).chain(args).collect();
            println!("cmd:     {argv:?}");
        }
        CommandKind::Seq(seq) => println!("seq:     {}", seq.join(", ")),
    }
    if let Some(cwd) = &command.cwd {
        println!("cwd:     {cwd}");
    }
    for (key, value) in &command.env {
        println!("env:     {key}={value}");
    }
    if !command.deps.is_empty() {
        println!("deps:    {} (parallel)", command.deps.join(", "));
    }
    if command.cache {
        println!("cache:   true");
    }
    if let Some(inputs) = &command.inputs {
        println!("inputs:  {}", inputs.join(", "));
    }
    if command.confirm {
        println!("confirm: true");
    }
    0
}

pub fn comp_commands(conf: &Xconf) {
    for name in conf.commands.keys().chain(conf.aliases.keys()) {
        println!("{name}");
    }
}

fn exec(
    invocation: &Invocation<'_>,
    command: &Command,
    cwd: Option<&Path>,
) -> io::Result<ExitStatus> {
    let mut proc = match invocation {
        Invocation::Shell(cmd) => {
            let mut proc = ProcCommand::new(SHELL_CMD);
            proc.arg(SHELL_ARG).arg(cmd);
            proc
        }
        Invocation::Exec { program, args } => {
            let path = Path::new(program);
            let mut proc = match cwd {
                Some(cwd)
                    if path.is_relative() && path.components().count() > 1 =>
                {
                    ProcCommand::new(std::path::absolute(cwd.join(path))?)
                }
                _ => ProcCommand::new(path),
            };
            proc.args(args);
            proc
        }
    };

    for (key, value) in &command.env {
        proc.env(key, value);
    }

    if let Some(cwd) = cwd {
        proc.current_dir(cwd);
    }

    proc.status()
}

fn ask_confirm(name: &str, final_cmd: &str) -> bool {
    eprint!("run `{name}`: {final_cmd} ? [y/N] ");
    let _ = io::stderr().flush();

    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(_) => matches!(line.trim().to_lowercase().as_str(), "y" | "yes"),
        Err(_) => false,
    }
}

fn cache_file(command: &Command, name: &str) -> Option<PathBuf> {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    command
        .base_dir
        .as_ref()
        .map(|base| base.join(".x-cache").join(safe))
}

fn command_inputs(command: &Command) -> Vec<PathBuf> {
    let base = command
        .base_dir
        .clone()
        .unwrap_or_else(|| PathBuf::from("."));
    match &command.inputs {
        Some(list) => list.iter().map(|p| base.join(p)).collect(),
        None => vec![base],
    }
}

/// Hash the inputs and the execution settings that can change the result.
fn command_fingerprint(
    command: &Command,
    invocation: &Invocation<'_>,
    cwd: Option<&Path>,
) -> u64 {
    let inputs = command_inputs(command);
    let files = fingerprint::fingerprint_inputs(&inputs);

    let mut hasher = DefaultHasher::new();
    files.hash(&mut hasher);
    invocation.hash(&mut hasher);
    command.env.hash(&mut hasher);
    match cwd {
        Some(dir) => dir.hash(&mut hasher),
        None => env::current_dir().ok().as_deref().hash(&mut hasher),
    }
    hasher.finish()
}

fn run_invocation(
    name: &str,
    invocation: Invocation<'_>,
    command: &Command,
    opts: &Opts,
) -> i32 {
    if opts.dry_run {
        println!("{}", invocation.display());
        return 0;
    }

    let cwd = command.cwd.as_deref().map(|cwd| {
        command
            .base_dir
            .as_deref()
            .unwrap_or_else(|| Path::new("."))
            .join(cwd)
    });

    // Incremental cache: skip when inputs have not changed since the
    // last successful run.
    let mut cache_write: Option<(PathBuf, u64)> = None;
    if command.cache {
        if let Some(path) = cache_file(command, name) {
            let fp = command_fingerprint(command, &invocation, cwd.as_deref());
            let hit = fs::read_to_string(&path)
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                == Some(fp);
            if hit {
                if !opts.quiet {
                    eprintln!("`{name}` is up to date (cached)");
                }
                return 0;
            }
            cache_write = Some((path, fp));
        }
    }

    if command.confirm && !ask_confirm(name, &invocation.display()) {
        eprintln!("aborted");
        return 1;
    }

    if !opts.quiet {
        eprintln!("==> {}", invocation.display());
    }

    let code = match exec(&invocation, command, cwd.as_deref()) {
        Ok(status) => status.code().unwrap_or(1),
        Err(err) => {
            eprintln!("failed to execute <{name}>: {err}");
            1
        }
    };

    if code == 0 {
        if let Some((path, fp)) = cache_write {
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(&path, fp.to_string());
        }
    }

    code
}

/// Run dependencies in parallel; return the first failure's exit code.
fn run_deps(
    deps: &[String],
    conf: &Xconf,
    opts: &Opts,
    stack: &[String],
) -> i32 {
    if deps.len() == 1 {
        let mut stack = stack.to_vec();
        return run_inner(&deps[0], &[], conf, opts, &mut stack);
    }

    if !opts.quiet {
        eprintln!("==> deps (parallel): {}", deps.join(", "));
    }

    std::thread::scope(|scope| {
        let handles: Vec<_> = deps
            .iter()
            .map(|dep| {
                let mut stack = stack.to_vec();
                scope.spawn(move || run_inner(dep, &[], conf, opts, &mut stack))
            })
            .collect();

        let mut first_failure = 0;
        for handle in handles {
            let code = handle.join().unwrap_or(1);
            if code != 0 && first_failure == 0 {
                first_failure = code;
            }
        }
        first_failure
    })
}

fn run_inner(
    name: &str,
    args: &[OsString],
    conf: &Xconf,
    opts: &Opts,
    stack: &mut Vec<String>,
) -> i32 {
    let name = match resolve(name, conf) {
        Ok(name) => name,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };

    let Some(command) = conf.commands.get(name) else {
        eprintln!("no such command <{name}>");
        if !conf.is_empty() {
            eprintln!("run `x --list` to see available commands");
        }
        return 1;
    };

    if stack.iter().any(|seen| seen == name) {
        eprintln!(
            "dependency cycle detected: {} -> {name}",
            stack.join(" -> ")
        );
        return 1;
    }
    if matches!(command.kind, CommandKind::Seq(_)) && !args.is_empty() {
        eprintln!(
            "command <{name}> is a sequence; extra arguments are not supported"
        );
        return 1;
    }
    stack.push(name.to_string());

    // Dependencies run first, in parallel, and gate the command itself.
    if !command.deps.is_empty() {
        let code = run_deps(&command.deps, conf, opts, stack);
        if code != 0 {
            stack.pop();
            return code;
        }
    }

    let code = match &command.kind {
        CommandKind::Shell(template) => {
            let args: Option<Vec<_>> = args
                .iter()
                .map(|arg| arg.to_str().map(str::to_owned))
                .collect();
            match args {
                Some(args) => run_invocation(
                    name,
                    Invocation::Shell(interpolate(template, &args)),
                    command,
                    opts,
                ),
                None => {
                    eprintln!("command <{name}> has a non-Unicode argument; use a `cmd` array to pass it unchanged");
                    1
                }
            }
        }
        CommandKind::Exec {
            program,
            args: template,
        } => {
            let args = expand_args(template, args);
            run_invocation(
                name,
                Invocation::Exec { program, args },
                command,
                opts,
            )
        }
        CommandKind::Seq(steps) => {
            let mut code = 0;
            for step in steps {
                code = run_inner(step, &[], conf, opts, stack);
                if code != 0 {
                    break;
                }
            }
            code
        }
    };

    stack.pop();
    code
}

fn watch_inputs(name: &str, conf: &Xconf) -> Vec<PathBuf> {
    let resolved = resolve(name, conf).unwrap_or(name);
    if let Some(command) = conf.commands.get(resolved) {
        if command.inputs.is_some() || command.base_dir.is_some() {
            return command_inputs(command);
        }
    }
    vec![env::current_dir().unwrap_or_else(|_| PathBuf::from("."))]
}

/// Run the command, then re-run it whenever its watched inputs change.
fn watch(name: &str, args: &[OsString], conf: &Xconf, opts: &Opts) -> i32 {
    let resolved = match resolve(name, conf) {
        Ok(name) => name,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let Some(command) = conf.commands.get(resolved) else {
        eprintln!("no such command <{resolved}>");
        if !conf.is_empty() {
            eprintln!("run `x --list` to see available commands");
        }
        return 1;
    };
    if matches!(command.kind, CommandKind::Seq(_)) && !args.is_empty() {
        eprintln!(
            "command <{resolved}> is a sequence; extra arguments are not supported"
        );
        return 1;
    }

    let inputs = watch_inputs(resolved, conf);
    eprintln!("watching for changes (ctrl-c to stop)");
    loop {
        let mut stack = Vec::new();
        let _ = run_inner(resolved, args, conf, opts, &mut stack);

        let fp = fingerprint::fingerprint_inputs(&inputs);
        loop {
            std::thread::sleep(Duration::from_millis(WATCH_POLL_MS));
            if fingerprint::fingerprint_inputs(&inputs) != fp {
                eprintln!("change detected — re-running `{name}`");
                break;
            }
        }
    }
}

pub fn run(name: &str, args: &[OsString], conf: &Xconf, opts: &Opts) -> i32 {
    if opts.watch {
        return watch(name, args, conf, opts);
    }
    let mut stack = Vec::new();
    run_inner(name, args, conf, opts, &mut stack)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn interpolate_without_args_keeps_template() {
        assert_eq!(interpolate("cargo test", &[]), "cargo test");
    }

    #[test]
    fn interpolate_appends_args_without_placeholder() {
        assert_eq!(
            interpolate("cargo test", &strings(&["--", "--nocapture"])),
            "cargo test -- --nocapture"
        );
    }

    #[test]
    fn interpolate_replaces_placeholder() {
        let quoted = if cfg!(windows) {
            "\"foo bar\""
        } else {
            "'foo bar'"
        };
        assert_eq!(
            interpolate(
                "cargo test {{args}} --verbose",
                &strings(&["foo bar"])
            ),
            format!("cargo test {quoted} --verbose")
        );
    }

    #[test]
    fn truncate_shortens_long_text() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("a much longer text", 10).chars().count(), 10);
    }
}
