# Using cargo-x

`cargo x <task>`, `cargo-x <task>`, and `x <task>` invoke the same runner. Put runner options before the task name. Arguments after the task name go to the task. The runner consumes an optional first `--` immediately after the task name. To forward a leading `--` to the program itself, put it after that separator. For example, `cargo x test -- -- --nocapture` forwards `--` and `--nocapture` to the configured test command.

```sh
cargo x --list
cargo x --show build
cargo x --dry-run build -- --release
cargo x build -- --release
```

## Define tasks

Save `x.toml` in the project or put task definitions in Cargo metadata.

```toml
# A shell command.
lint = "cargo clippy --workspace --all-targets -- -D warnings"

# Run tasks in order and stop on the first failure.
ci = ["lint", "test"]

[test]
cmd = ["cargo", "test", "{{args}}", "--workspace"]
desc = "Run workspace tests"
cwd = "."
env = { RUST_LOG = "warn" }
deps = ["prepare"]

[prepare]
cmd = ["cargo", "check", "--workspace"]

[alias]
t = "test"
```

A named table takes either `cmd` or `seq`. A string `cmd` runs through `sh -c` on Unix or `cmd.exe /c` on Windows. Use this form for shell syntax. An array `cmd` takes a program as its first element and passes the following elements as literal arguments. Use a native executable for direct argument forwarding. Use a shell command to invoke Windows batch files or built-in commands.

For a script that uses Bash syntax, choose Bash explicitly:

```toml
[build]
cmd = ["bash", "./tools/build.sh", "{{args}}"]
```

For an inline script such as `cmd = ["bash", "-c", "build_tool \"$@\"", "build", "{{args}}"]`, `build` is Bash's `$0`. Caller arguments follow it and are available through `"$@"`.

In an array, put `"{{args}}"` in its own element to insert the caller's arguments at that position. With no caller arguments, the element is omitted. In a string, the same marker inserts shell-escaped text. If the marker is absent, caller arguments are appended. For example, `cargo x test -- --locked` above passes `--locked` as a separate argument before `--workspace`. Shell commands require Unicode caller arguments.

| Field | Behavior |
| --- | --- |
| `cmd` | Shell string or array containing a program followed by arguments. |
| `seq` | An ordered array of task names. The sequence stops on the first failure and takes no caller arguments. |
| `desc` | Describes the task in `--list` and `--show`. |
| `cwd` | Execution directory, relative to the file defining the task. Without it, the task inherits the caller's working directory. A relative program path such as `./bin/tool` resolves from the task's working directory. |
| `env` | Environment values added to or overriding the child's inherited environment. |
| `deps` | Tasks to run in parallel before the main task. A failure stops the main task. Caller arguments are passed to the main command only. |
| `confirm` | Ask before executing the command. |
| `cache` | Skip command execution when the stored fingerprint of a prior successful run still matches. |
| `inputs` | Files and directories to fingerprint for cache and watch mode, relative to the defining file. Defaults to the defining directory. |

For cache fingerprints, cargo-x checks input paths, sizes, and modification times, along with arguments and explicit execution settings. Use `inputs` to narrow the scope. Keep environment-dependent tasks uncached when their inherited environment can change the result. Add `.x-cache/` to the project's ignore file when enabling caching.

Use `[alias]` for task shortcuts. In the same file or metadata section, a shortcut takes precedence over a task with the same name. A top-level string or sequence named `alias` defines an ordinary task.

You can define a task named `x`. Run it with `x x`, `cargo x x`, or `cargo-x -- x`; running `cargo-x x` directly treats the first `x` as Cargo's subcommand argument and lists tasks instead.

## Where tasks come from

Later definitions override earlier tasks or shortcuts of the same name.

1. Auto-detected tasks.
2. `~/.x.toml`.
3. `[workspace.metadata.x]` in the workspace manifest, if present.
4. The workspace root's `x.toml`.
5. The root package's `[package.metadata.x]` when invoked from a workspace member with its own manifest.
6. Other `x.toml` files from the workspace root down to the current directory, with the nearest file taking precedence. Outside Cargo projects, cargo-x searches the current directory and its parents.
7. `[package.metadata.x]` in the current package manifest.

From any workspace member, you can see tasks defined in the workspace root. A root task with `cwd = "."` runs from the workspace root even when invoked from a member.

For a machine without Cargo, use the standalone `x` or `cargo-x` executable. Both load `~/.x.toml`, search for `x.toml` from the current directory up through its parents, and then load `[package.metadata.x]` from the current directory's `Cargo.toml` if present.

For Rust projects with a `Cargo.toml`, cargo-x offers `build`, `test`, `check`, `clippy`, `fmt`, `doc`, `run`, `bench`, `release`, and `update`. It also discovers scripts and tasks from the project's existing build files. Use `cargo x --list` to see discovered names and their sources, and `cargo x --show <task>` to inspect the command it will run.

Use `cargo x --no-auto --list` to see only explicitly defined tasks.

## Pin cargo-x in a Cargo workspace

For team projects and CI, the repository can seed its own entry point with Cargo and the workspace lockfile. Add `tools/project-commands` to the workspace members and create its manifest.

```toml
[package]
name = "project-commands"
version = "0.1.0"
edition = "2021"
publish = false

[dependencies]
cargo-x = "=0.4.2"
```

Create `tools/project-commands/src/main.rs`.

```rust
fn main() {
    cargo_x::start().unwrap_or_else(|error| {
        eprintln!("{error:#}");
        std::process::exit(1);
    });
}
```

Add the Cargo alias to the workspace's `.cargo/config.toml`.

```toml
[alias]
x = ["run", "--quiet", "--locked", "--package", "project-commands", "--"]
```

Generate or update the workspace lockfile and commit it together with the entry point, Cargo configuration, and `x.toml`. Run `cargo x --version` and `cargo x --list` from the workspace root or a member. Cargo builds the pinned runner on first use. Use the workspace member name in the alias so it resolves from subdirectories, and keep that package name distinct from `cargo-x` so `cargo x x` forwards `x` to the task.

### Coexisting with a global installation

When a repository defines `[alias] x` in `.cargo/config.toml` and a global `cargo-x` executable is also on `PATH` (for example `~/.cargo/bin/cargo-x`), Cargo emits `user-defined alias 'x' is shadowing an external subcommand` and plans to make that conflict a hard error ([Cargo #10049](https://github.com/rust-lang/cargo/issues/10049)).

Pinned repositories need no global installation. If a global `cargo-x` binary is already installed, remove it with `cargo uninstall cargo-x`. To keep a global runner for unpinned projects without shadowing workspace aliases, install only the standalone `x` binary:

```sh
cargo install cargo-x --locked --bin x
```

Tasks can invoke project-specific programs through the same file. For example, if the workspace has a `project-tools` package, register its generator like this.

```toml
[generate]
cmd = ["cargo", "run", "--quiet", "--locked", "-p", "project-tools", "--", "generate"]
cwd = "."
```

For an entry point that needs the status directly, `cargo_x::run_os(std::env::args_os().skip(1))` returns it without exiting the process.

## Command reference

| Command or option | Purpose |
| --- | --- |
| `--list`, `-l` | List discovered tasks and their sources. Also the default with no task. |
| `--show <task>`, `-s` | Inspect the selected definition. |
| `--dry-run <task>`, `-n` | Display the expanded command or argument array without running it. |
| `--quiet <task>`, `-q` | Suppress command echo while keeping task output. |
| `--watch <task>`, `-w` | Run once, then run again when project files change. Stop with Ctrl-C. |
| `--no-auto` | Disable automatically detected tasks. |
| `--init` | Create a starter `x.toml` in the current directory. |
| `--completions <shell>` | Print a completion script for bash, zsh, or fish. |
| `--version`, `-V` | Print the runner version. |
| `--help`, `-h` | Show CLI help. |

Watch mode ignores `.git`, `target`, `node_modules`, and `.x-cache` directories. The runner propagates numeric command exit codes, so the same task can gate local and CI checks.
