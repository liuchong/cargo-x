---
name: cargo-x
description: Discover, inspect, run, or define project tasks with cargo-x. Use for repositories that document cargo x, use x.toml or Cargo x metadata, or explicitly want to adopt cargo-x for build, test, code generation, and CI tasks.
---

# cargo-x

Use the project-pinned `cargo x` entry point when the repository declares `[alias] x` in `.cargo/config.toml` — no global installation is needed. Outside pinned repositories, use an installed `x` or `cargo x` at the version documented by the project. Follow the project's setup for a missing runner.

Do not install global `cargo-x` alongside repositories that pin `[alias] x`: having `cargo-x` on `PATH` triggers Cargo's `user-defined alias 'x' is shadowing an external subcommand` warning ([Cargo #10049](https://github.com/rust-lang/cargo/issues/10049)), which will become a hard error. If that warning appears, uninstall global `cargo-x` (`cargo uninstall cargo-x`), and if a global runner is still needed for unpinned projects, install only the standalone `x` binary with `cargo install cargo-x --locked --bin x`.

## Use existing tasks

1. Read the project instructions and inspect `x.toml` or the relevant Cargo metadata. Run `cargo x --list` from the project to discover names and definition sources.
2. Use `cargo x --show <task>` and, when the exact command matters, `cargo x --dry-run <task> -- <args>`.
3. Run the named task with `cargo x <task> -- <args>`. Check the exit status and output. When a task runs a sequence, pass arguments to the intended individual task.

Workspace tasks are visible from member directories. Where a task assumes workspace-relative inputs, check that its `cwd` is declared in the workspace definition.

## Define tasks

- Use a detailed `cmd` array when a program should receive exact arguments. Use a string for shell syntax. Use `seq` or a top-level task-name list for ordered tasks and `deps` for parallel prerequisites.
- Use a separate `"{{args}}"` array element to insert arguments before fixed trailing options. Without it, arguments are appended. Caller arguments go to the main command after prerequisites pass.
- Give a shared task a clear name and purpose. Let the task call the project's existing tool or script when the implementation is already maintained there.
- Use a workspace launcher and committed lockfile when a project requires a reproducible entry point on a fresh checkout.

See the [cargo-x usage guide](https://github.com/liuchong/cargo-x/blob/master/docs/usage.md) for config precedence, examples, and the workspace launcher setup.
