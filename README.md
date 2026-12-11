# cargo-x

[![Build status](https://github.com/liuchong/cargo-x/actions/workflows/rust.yml/badge.svg)](https://github.com/liuchong/cargo-x/actions/workflows/rust.yml)
[![crates.io](https://img.shields.io/crates/v/cargo-x.svg)](https://crates.io/crates/cargo-x)
[![API docs](https://docs.rs/cargo-x/badge.svg)](https://docs.rs/cargo-x)

Run project tasks with `cargo x` or `x`. Define tasks in one `x.toml`, or discover commands from a project's existing build files. A task can be a shell command, a program with literal arguments, or an ordered list of tasks.

## Quick start

If a repository [pins `cargo-x` in its Cargo workspace](docs/usage.md#pin-cargo-x-in-a-cargo-workspace), run `cargo x --list` directly without installing anything globally.

To install a global runner that coexists cleanly with pinned `[alias] x` repositories (avoiding Cargo's external-subcommand shadowing conflict in [Cargo #10049](https://github.com/rust-lang/cargo/issues/10049)), install only the standalone `x` binary:

```sh
cargo install cargo-x --locked --bin x
x --list
```

If you do not use workspace `[alias] x` and want global `cargo x` as well, install the full crate:

```sh
cargo install cargo-x --locked
cargo x --list
```

For a Rust project, `cargo x test` runs the detected test command. To share a workflow with your team, commit an `x.toml` like this one.

```toml
lint = "cargo clippy --workspace --all-targets -- -D warnings"
ci = ["lint", "test"]

[test]
cmd = "cargo test --workspace {{args}}"
desc = "Run workspace tests"
cwd = "."
```

```sh
cargo x --show test
cargo x --dry-run test -- --lib
cargo x test -- --lib
cargo x ci
```

A string command runs through the system shell, so it can use pipes and redirects. Starting in `0.4.2`, `cmd` in a named table can also be an array such as `["cargo", "test", "--workspace", "{{args}}"]` to invoke a program directly and keep argument boundaries intact. Use `cwd` and `env` to make the execution context explicit. Add prerequisites with `deps`, opt in to incremental execution with `cache` and `inputs`, or run a task again on file changes with `--watch`.

## Guides

- [Configure and run tasks](docs/usage.md)
- [Pin cargo-x in a Cargo workspace](docs/usage.md#pin-cargo-x-in-a-cargo-workspace) to run it from a fresh checkout without a global installation.
- [Use the cargo-x Skill](skills/cargo-x/SKILL.md) to help coding agents find, inspect, and maintain your project's tasks.

Licensed under either [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option. Contributors are asked to sign a CLA.
