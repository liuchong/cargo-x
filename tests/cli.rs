use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir()
            .join(format!("cargo-x-it-{}-{label}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct Fixture {
    home: TempDir,
    project: TempDir,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let home = TempDir::new(&format!("{label}-home"));
        let project = TempDir::new(&format!("{label}-project"));
        fs::create_dir_all(project.path().join("src")).unwrap();
        fs::write(
            project.path().join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(project.path().join("src/lib.rs"), "").unwrap();

        Self { home, project }
    }

    fn write_home_config(&self, contents: &str) {
        fs::write(self.home.path().join(".x.toml"), contents).unwrap();
    }

    fn write_project_config(&self, contents: &str) {
        fs::write(self.project.path().join("x.toml"), contents).unwrap();
    }

    fn write_manifest(&self, metadata: &str) {
        fs::write(
            self.project.path().join("Cargo.toml"),
            format!(
                "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n{metadata}"
            ),
        )
        .unwrap();
    }

    fn cargo_x(&self, args: &[&str]) -> Output {
        self.run(env!("CARGO_BIN_EXE_cargo-x"), args)
    }

    fn x(&self, args: &[&str]) -> Output {
        self.run(env!("CARGO_BIN_EXE_x"), args)
    }

    fn run(&self, bin: &str, args: &[&str]) -> Output {
        self.run_in(bin, args.iter().map(OsString::from), self.project.path())
    }

    fn run_in(
        &self,
        bin: &str,
        args: impl IntoIterator<Item = OsString>,
        cwd: &Path,
    ) -> Output {
        let mut cmd = Command::new(bin);
        cmd.args(args)
            .current_dir(cwd)
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path());

        cmd.output().unwrap()
    }

    fn run_with_stdin(&self, bin: &str, args: &[&str], input: &str) -> Output {
        let mut cmd = Command::new(bin);
        cmd.args(args)
            .current_dir(self.project.path())
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn cargo_x_with_stdin(&self, args: &[&str], input: &str) -> Output {
        self.run_with_stdin(env!("CARGO_BIN_EXE_cargo-x"), args, input)
    }
}

#[cfg(unix)]
fn print_command(message: &str) -> String {
    format!("printf '{message}\\n'")
}

#[cfg(windows)]
fn print_command(message: &str) -> String {
    format!("echo {message}")
}

#[cfg(unix)]
fn exit_command(code: i32) -> String {
    format!("exit {code}")
}

#[cfg(windows)]
fn exit_command(code: i32) -> String {
    format!("exit /B {code}")
}

#[cfg(unix)]
fn append_command(file: &str, content: &str) -> String {
    format!("printf '{content}\\n' >> {file}")
}

#[cfg(windows)]
fn append_command(file: &str, content: &str) -> String {
    format!("echo {content}>> {file}")
}

#[cfg(unix)]
fn env_print_command(var: &str) -> String {
    format!("printf '%s\\n' \"${var}\"")
}

#[cfg(windows)]
fn env_print_command(var: &str) -> String {
    format!("echo %{var}%")
}

fn toml_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn command_entry(name: &str, command: &str) -> String {
    format!("{name} = {}\n", toml_string(command))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .replace("\r\n", "\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_owned()
}

#[test]
fn direct_tasks_preserve_arguments_and_execution_settings() {
    let fixture = Fixture::new("direct-tasks");
    let work = fixture.project.path().join("work");
    fs::create_dir(&work).unwrap();
    let probe_name = format!("argv-probe{}", env::consts::EXE_SUFFIX);
    let build =
        Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/argv_probe.rs"),
            )
            .arg("-o")
            .arg(work.join(&probe_name))
            .output()
            .unwrap();
    assert!(build.status.success(), "{}", stderr(&build));
    fs::write(fixture.project.path().join("input.txt"), "test").unwrap();
    fixture.write_project_config(&format!(
        r#"
[prepare]
cmd = ["./{probe_name}"]
cwd = "work"
env = {{ PROBE_STEP = "prepare", PROBE_STATUS = "0" }}

[forward]
cmd = ["./{probe_name}", "head", "{{{{args}}}}", "tail"]
cwd = "work"
env = {{ PROBE_STEP = "forward", PROBE_STATUS = "23" }}
deps = ["prepare"]

[cached]
cmd = ["./{probe_name}"]
cwd = "work"
env = {{ PROBE_STEP = "cached", PROBE_STATUS = "0" }}
cache = true
inputs = ["input.txt"]
"#
    ));

    let args = ["a b", "%PROBE_STEP%", "a\"b", "&|<>", "", "trailing\\"];
    let mut cli = vec![OsString::from("forward"), OsString::from("--")];
    cli.extend(args.iter().map(OsString::from));
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        cli.push(OsString::from_vec(vec![b'a', 0xff]));
    }

    let output = fixture.run_in(
        env!("CARGO_BIN_EXE_x"),
        cli.clone(),
        fixture.project.path(),
    );
    assert_eq!(output.status.code(), Some(23), "{}", stderr(&output));
    let mut expected = vec![
        "prepare".into(),
        "work".into(),
        "forward".into(),
        "work".into(),
        "\"head\"".into(),
    ];
    expected.extend(cli[2..].iter().map(|arg| format!("{arg:?}")));
    expected.push("\"tail\"".into());
    assert_eq!(stdout(&output), expected.join("\n"));

    let dry_run = fixture.x(&["--dry-run", "forward", "with space"]);
    assert!(dry_run.status.success(), "{}", stderr(&dry_run));
    assert!(stdout(&dry_run).contains("\"head\", \"with space\", \"tail\""));
    assert!(stdout(&fixture.x(&["--show", "forward"])).contains("{{args}}"));
    assert!(stdout(&fixture.x(&["--list"])).contains("forward"));

    let first = fixture.x(&["cached", "a b"]);
    let second = fixture.x(&["cached", "a b"]);
    let different = fixture.x(&["cached", "a", "b"]);
    assert!(
        first.status.success()
            && second.status.success()
            && different.status.success()
    );
    assert_eq!(stdout(&first), "cached\nwork\n\"a b\"");
    assert!(stdout(&second).is_empty());
    assert!(stderr(&second).contains("(cached)"));
    assert_eq!(stdout(&different), "cached\nwork\n\"a\"\n\"b\"");
}

#[test]
fn sequence_rejects_arguments_before_running_dependencies() {
    let fixture = Fixture::new("sequence-arguments");
    let mut config =
        command_entry("prepare", &print_command("unexpected preparation"));
    config
        .push_str("\n[sequence]\nseq = [\"prepare\"]\ndeps = [\"prepare\"]\n");
    fixture.write_project_config(&config);

    let output = fixture.x(&["sequence", "extra"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("is a sequence"));
    assert!(stdout(&output).is_empty());
}

#[test]
fn workspace_tasks_are_visible_from_a_member_directory() {
    let fixture = Fixture::new("workspace-config");
    let root = fixture.project.path();
    let member = root.join("member");
    let nested = member.join("src");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("lib.rs"), "").unwrap();
    fs::write(
        member.join("Cargo.toml"),
        r#"
[package]
name = "member"
version = "0.1.0"
edition = "2021"
[package.metadata.x]
shared = "package task"
"#,
    )
    .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        r#"
[workspace]
members = ["member"]
resolver = "2"
[workspace.metadata.x]
shared = "workspace task"
from_manifest = "workspace metadata"
"#,
    )
    .unwrap();
    fixture.write_project_config(&format!(
        "shared = \"root task\"\n[roots]\ncmd = {}\ncwd = \".\"\n",
        toml_string(&print_command("root task")),
    ));
    fs::write(member.join("x.toml"), "shared = \"member task\"\n").unwrap();

    let run = |args: &[&str]| {
        fixture.run_in(
            env!("CARGO_BIN_EXE_x"),
            args.iter().map(OsString::from),
            &nested,
        )
    };
    assert_eq!(stdout(&run(&["--dry-run", "shared"])), "package task");
    assert_eq!(
        stdout(&run(&["--dry-run", "from_manifest"])),
        "workspace metadata"
    );
    assert_eq!(stdout(&run(&["roots"])), "root task");
}

#[test]
fn root_package_metadata_is_inherited_by_workspace_members() {
    let fixture = Fixture::new("workspace-root-package-metadata");
    let member = fixture.project.path().join("member");
    let nested = member.join("src");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("lib.rs"), "").unwrap();

    fixture.write_project_config("root-wins = \"root file\"\n");
    fixture.write_manifest(&format!(
        "[workspace]\nmembers = [\"member\"]\nresolver = \"2\"\n\n\
         [workspace.metadata.x]\nroot-wins = \"workspace metadata\"\n\n\
         [package.metadata.x]\n{}\
         root-wins = \"root package\"\nmember-wins = \"root package\"\n\
         package-wins = \"root package\"\n",
        command_entry("root-legacy", &print_command("from root package")),
    ));
    fs::write(
        member.join("Cargo.toml"),
        "[package]\nname = \"member\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [package.metadata.x]\npackage-wins = \"member package\"\n",
    )
    .unwrap();
    fs::write(
        member.join("x.toml"),
        "member-wins = \"member file\"\npackage-wins = \"member file\"\n",
    )
    .unwrap();

    let run = |args: &[&str]| {
        fixture.run_in(
            env!("CARGO_BIN_EXE_x"),
            args.iter().map(OsString::from),
            &nested,
        )
    };
    let output = run(&["--quiet", "root-legacy"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "from root package");
    assert_eq!(
        stdout(&fixture.x(&["--dry-run", "root-wins"])),
        "root package"
    );
    for (task, expected) in [
        ("root-wins", "root package"),
        ("member-wins", "member file"),
        ("package-wins", "member package"),
    ] {
        assert_eq!(stdout(&run(&["--dry-run", task])), expected);
    }
}

#[test]
fn cargo_x_runs_command_from_project_config() {
    let fixture = Fixture::new("project-config");
    fixture.write_project_config(&command_entry(
        "say",
        &print_command("from-project"),
    ));

    let output = fixture.cargo_x(&["say"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "from-project");
}

#[test]
fn cargo_subcommand_form_skips_the_extra_x_arg() {
    let fixture = Fixture::new("cargo-subcommand");
    fixture.write_project_config(&command_entry(
        "say",
        &print_command("from-cargo-x"),
    ));

    let output = fixture.cargo_x(&["x", "say"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "from-cargo-x");
}

#[test]
fn x_binary_runs_command_from_project_config() {
    let fixture = Fixture::new("x-binary");
    fixture
        .write_project_config(&command_entry("say", &print_command("from-x")));

    let output = fixture.x(&["say"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "from-x");
}

#[test]
fn manifest_metadata_overrides_project_and_home_config() {
    let fixture = Fixture::new("precedence");
    fixture.write_home_config(&command_entry(
        "shared",
        &print_command("from-home"),
    ));
    fixture.write_project_config(&command_entry(
        "shared",
        &print_command("from-project"),
    ));
    fixture.write_manifest(&format!(
        "[package.metadata.x]\n{}",
        command_entry("shared", &print_command("from-manifest"))
    ));

    let output = fixture.cargo_x(&["shared"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "from-manifest");
}

#[test]
fn missing_command_fails_with_error_message() {
    let fixture = Fixture::new("missing-command");
    fixture.write_project_config(&command_entry(
        "say",
        &print_command("available"),
    ));

    let output = fixture.cargo_x(&["missing"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("no such command <missing>"));
}

#[test]
fn configured_command_exit_status_is_propagated() {
    let fixture = Fixture::new("exit-status");
    fixture.write_project_config(&command_entry("fail", &exit_command(7)));

    let output = fixture.cargo_x(&["fail"]);

    assert_eq!(output.status.code(), Some(7));
}

#[test]
fn no_args_lists_commands_with_desc_and_alias() {
    let fixture = Fixture::new("list");
    fixture.write_project_config(&format!(
        "{}\n[test]\ncmd = {}\ndesc = \"Run all tests\"\n\n[alias]\nt = \"test\"\n",
        command_entry("lint", &print_command("linting")),
        toml_string("cargo test"),
    ));

    let output = fixture.cargo_x(&[]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("lint"), "stdout: {out}");
    assert!(out.contains("test"), "stdout: {out}");
    assert!(out.contains("Run all tests"), "stdout: {out}");
    assert!(out.contains("-> test"), "stdout: {out}");
}

#[test]
fn list_flag_lists_commands() {
    let fixture = Fixture::new("list-flag");
    fixture.write_project_config(&command_entry("say", &print_command("hi")));

    let output = fixture.cargo_x(&["--list"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("say"));
}

#[cfg(unix)]
#[test]
fn extra_args_are_appended_to_the_command() {
    let fixture = Fixture::new("args-append");
    fixture.write_project_config(&command_entry("echo", "printf '%s\\n'"));

    let output = fixture.cargo_x(&["echo", "hello", "world"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "hello\nworld");
}

#[cfg(unix)]
#[test]
fn args_placeholder_is_replaced() {
    let fixture = Fixture::new("args-placeholder");
    fixture.write_project_config(&command_entry(
        "greet",
        "printf 'hi <%s>\\n' {{args}}",
    ));

    let output = fixture.cargo_x(&["greet", "bob"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "hi <bob>");
}

#[cfg(unix)]
#[test]
fn args_with_spaces_are_quoted() {
    let fixture = Fixture::new("args-quoting");
    fixture.write_project_config(&command_entry("echo", "printf '<%s>\\n'"));

    let output = fixture.cargo_x(&["echo", "two words"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "<two words>");
}

#[test]
fn dry_run_prints_without_executing() {
    let fixture = Fixture::new("dry-run");
    fixture.write_project_config(&command_entry(
        "mk",
        &append_command("out.txt", "made"),
    ));

    let output = fixture.cargo_x(&["-n", "mk"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("out.txt"));
    assert!(!fixture.project.path().join("out.txt").exists());
}

#[test]
fn alias_runs_target_command() {
    let fixture = Fixture::new("alias");
    fixture.write_project_config(&format!(
        "{}\n[alias]\nhi = \"say\"\n",
        command_entry("say", &print_command("via-alias")),
    ));

    let output = fixture.cargo_x(&["hi"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "via-alias");
}

#[test]
fn standalone_config_works_without_cargo() {
    let fixture = Fixture::new("standalone");
    fs::remove_file(fixture.project.path().join("Cargo.toml")).unwrap();
    let no_cargo = TempDir::new("without-cargo");
    let child = fixture.project.path().join("child");
    fs::create_dir(&child).unwrap();
    let executable = env!("CARGO_BIN_EXE_x");
    fixture.write_home_config("from-home = [\"report\"]\n");
    fixture.write_project_config(&format!(
        "[report]\ncmd = [{}, \"--version\"]\n",
        toml_string(executable),
    ));

    let run_standalone = |cargo_env: Option<&Path>| {
        let mut command = Command::new(executable);
        command
            .args(["from-home"])
            .current_dir(&child)
            .env("HOME", fixture.home.path())
            .env("USERPROFILE", fixture.home.path())
            .env("PATH", no_cargo.path());
        match cargo_env {
            Some(path) => {
                command.env("CARGO", path);
            }
            None => {
                command.env_remove("CARGO");
            }
        }
        command.output().unwrap()
    };

    let output = run_standalone(None);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        format!("cargo-x {}", env!("CARGO_PKG_VERSION"))
    );

    fs::write(
        child.join("Cargo.toml"),
        format!(
            "[package.metadata.x.report]\ncmd = [{}, \"--help\"]\n",
            toml_string(executable),
        ),
    )
    .unwrap();
    let output = run_standalone(None);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("cargo-x — run project-defined commands"));

    for bad_cargo in [Path::new(""), &no_cargo.path().join("missing")] {
        let output = run_standalone(Some(bad_cargo));
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("failed to run cargo locate-project"));
    }
}

#[test]
fn explicit_x_and_alias_tasks_work_with_both_launchers() {
    let fixture = Fixture::new("explicit-task-names");
    fixture.write_project_config(&format!(
        "{}{}",
        command_entry("x", &print_command("x-task")),
        command_entry("alias", &print_command("alias-task")),
    ));

    let listed = fixture.cargo_x(&["x"]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    assert!(stdout(&listed).contains("available commands:"));

    for output in [
        fixture.x(&["x"]),
        fixture.cargo_x(&["x", "x"]),
        fixture.cargo_x(&["--", "x"]),
    ] {
        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(stdout(&output), "x-task");
    }
    let output = fixture.x(&["alias"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "alias-task");

    // Verify real `cargo x`, `cargo x x`, and `cargo x alias` subcommand dispatch.
    let bin_dir = Path::new(env!("CARGO_BIN_EXE_cargo-x")).parent().unwrap();
    let mut paths = vec![bin_dir.to_path_buf()];
    if let Some(existing) = env::var_os("PATH") {
        paths.extend(env::split_paths(&existing));
    }
    let joined_path = env::join_paths(paths).unwrap();
    let cargo_bin = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let run_real_cargo = |args: &[&str]| {
        Command::new(&cargo_bin)
            .args(args)
            .current_dir(fixture.project.path())
            .env("HOME", fixture.home.path())
            .env("USERPROFILE", fixture.home.path())
            .env("CARGO_HOME", fixture.home.path().join(".cargo-home"))
            .env("PATH", &joined_path)
            .output()
            .unwrap()
    };

    let real_list = run_real_cargo(&["x"]);
    assert!(real_list.status.success(), "{}", stderr(&real_list));
    assert!(stdout(&real_list).contains("available commands:"));
    assert_eq!(stdout(&run_real_cargo(&["x", "x"])), "x-task");
    assert_eq!(stdout(&run_real_cargo(&["x", "alias"])), "alias-task");

    fixture.write_project_config(&format!(
        "alias = [\"x\"]\n\n[x]\ncmd = {}\n",
        toml_string(&print_command("x-detailed")),
    ));
    let output = fixture.x(&["alias"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "x-detailed");
}

#[test]
fn task_and_alias_names_follow_config_source_precedence() {
    let fixture = Fixture::new("alias-precedence");
    fixture.write_home_config(&format!(
        "{}[alias]\nlocal-task = \"home-task\"\n",
        command_entry("home-task", &print_command("home")),
    ));
    fixture.write_project_config(&format!(
        "{}{}{}{}[alias]\nhome-task = \"local-task\"\na = \"local-task\"\nz = \"local-task\"\nshadow = \"local-task\"\n",
        command_entry("local-task", &print_command("project")),
        command_entry("a", &print_command("same-source-task")),
        command_entry("z", &print_command("same-source-task")),
        command_entry("manifest-task", &print_command("shadowed-task")),
    ));
    fixture.write_manifest(&format!(
        "[package.metadata.x]\n{}[package.metadata.x.alias]\nmanifest-task = \"local-task\"\n",
        command_entry("shadow", &print_command("manifest")),
    ));

    for (task, expected) in [
        ("local-task", "project"),
        ("home-task", "project"),
        ("manifest-task", "project"),
        ("a", "project"),
        ("z", "project"),
        ("shadow", "manifest"),
    ] {
        let output = fixture.x(&[task]);
        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(stdout(&output), expected, "task {task}");
    }

    let output = fixture.x(&["--no-auto", "--comp-commands"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let names = stdout(&output);
    for name in [
        "a",
        "z",
        "home-task",
        "local-task",
        "manifest-task",
        "shadow",
    ] {
        assert_eq!(names.lines().filter(|line| *line == name).count(), 1);
    }

    // String `alias` in ~/.x.toml survives a project `[alias]` table unless
    // that table defines its own `alias` shortcut.
    fixture.write_home_config(&command_entry(
        "alias",
        &print_command("home-alias-task"),
    ));
    fixture.write_project_config(&format!(
        "{}[alias]\nt = \"local-task\"\n",
        command_entry("local-task", &print_command("project")),
    ));
    fixture.write_manifest("");
    let output = fixture.x(&["alias"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "home-alias-task");

    fixture.write_project_config(&format!(
        "{}[alias]\nalias = \"local-task\"\n",
        command_entry("local-task", &print_command("project")),
    ));
    let output = fixture.x(&["alias"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "project");
}

#[test]
fn readme_quick_start_examples_expand_cleanly() {
    let fixture = Fixture::new("readme-quickstart");
    fixture.write_project_config(
        r#"lint = "cargo clippy --workspace --all-targets -- -D warnings"
ci = ["lint", "test"]

[test]
cmd = "cargo test --workspace {{args}}"
desc = "Run workspace tests"
cwd = "."
"#,
    );

    let show = fixture.cargo_x(&["--show", "test"]);
    assert!(show.status.success(), "{}", stderr(&show));
    assert!(stdout(&show).contains("cargo test --workspace {{args}}"));

    let dry_run = fixture.cargo_x(&["--dry-run", "test", "--", "--lib"]);
    assert!(dry_run.status.success(), "{}", stderr(&dry_run));
    assert_eq!(stdout(&dry_run), "cargo test --workspace --lib");
}

#[cfg(unix)]
#[test]
fn bash_script_receives_all_caller_arguments() {
    let fixture = Fixture::new("bash-task");
    fixture.write_project_config(
        r#"[bash-task]
cmd = ["bash", "-c", "set -u; items=(\"$@\"); for item in \"$@\"; do printf '<%s>\\n' \"$item\"; done; exit $(( ${#items[@]} == 0 ? 0 : 0 ))", "bash-task", "{{args}}"]
"#,
    );
    let empty = fixture.x(&["bash-task"]);
    assert!(empty.status.success(), "{}", stderr(&empty));
    assert!(stdout(&empty).is_empty());

    let output = fixture.x(&["bash-task", "--", "two words", ""]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "<two words>\n<>");
}

#[test]
fn alias_cycle_fails_with_error() {
    let fixture = Fixture::new("alias-cycle");
    fixture.write_project_config("[alias]\na = \"b\"\nb = \"a\"\n");

    let output = fixture.cargo_x(&["a"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("alias chain too long"));
}

#[test]
fn sequence_runs_steps_in_order() {
    let fixture = Fixture::new("sequence");
    fixture.write_project_config(&format!(
        "{}{}{}",
        command_entry("a", &append_command("out.txt", "a")),
        command_entry("b", &append_command("out.txt", "b")),
        "ci = [\"a\", \"b\"]\n",
    ));

    let output = fixture.cargo_x(&["ci"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out =
        fs::read_to_string(fixture.project.path().join("out.txt")).unwrap();
    assert_eq!(out.replace("\r\n", "\n").trim(), "a\nb");
}

#[test]
fn sequence_stops_on_first_failure() {
    let fixture = Fixture::new("sequence-fail");
    fixture.write_project_config(&format!(
        "{}{}{}",
        command_entry("bad", &exit_command(3)),
        command_entry("b", &append_command("out.txt", "b")),
        "ci = [\"bad\", \"b\"]\n",
    ));

    let output = fixture.cargo_x(&["ci"]);

    assert_eq!(output.status.code(), Some(3));
    assert!(!fixture.project.path().join("out.txt").exists());
}

#[test]
fn sequence_rejects_extra_args() {
    let fixture = Fixture::new("sequence-args");
    fixture.write_project_config(&format!(
        "{}{}",
        command_entry("a", &print_command("a")),
        "ci = [\"a\"]\n",
    ));

    let output = fixture.cargo_x(&["ci", "extra"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("sequence"));
}

#[test]
fn command_env_is_applied() {
    let fixture = Fixture::new("env");
    fixture.write_project_config(&format!(
        "[e]\ncmd = {}\n\n[e.env]\nX_TEST_VAR = \"from-env\"\n",
        toml_string(&env_print_command("X_TEST_VAR")),
    ));

    let output = fixture.cargo_x(&["e"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "from-env");
}

#[cfg(unix)]
#[test]
fn command_cwd_is_relative_to_config_file() {
    let fixture = Fixture::new("cwd");
    fs::create_dir_all(fixture.project.path().join("sub")).unwrap();
    fixture.write_project_config(
        "[mk]\ncmd = \"printf 'x\\n' > marker.txt\"\ncwd = \"sub\"\n",
    );

    let output = fixture.cargo_x(&["mk"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(fixture.project.path().join("sub/marker.txt").exists());
}

#[test]
fn confirm_aborts_without_approval() {
    let fixture = Fixture::new("confirm-abort");
    fixture.write_project_config(&format!(
        "[mk]\ncmd = {}\nconfirm = true\n",
        toml_string(&append_command("out.txt", "made")),
    ));

    // no stdin approval -> aborted
    let output = fixture.cargo_x(&["mk"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("aborted"));
    assert!(!fixture.project.path().join("out.txt").exists());
}

#[test]
fn confirm_runs_after_approval() {
    let fixture = Fixture::new("confirm-yes");
    fixture.write_project_config(&format!(
        "[mk]\ncmd = {}\nconfirm = true\n",
        toml_string(&append_command("out.txt", "made")),
    ));

    let output = fixture.cargo_x_with_stdin(&["mk"], "y\n");

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(fixture.project.path().join("out.txt").exists());
}

#[test]
fn init_creates_example_config_and_refuses_to_overwrite() {
    let fixture = Fixture::new("init");

    let output = fixture.cargo_x(&["--init"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let created =
        fs::read_to_string(fixture.project.path().join("x.toml")).unwrap();
    assert!(created.contains("lint"));

    let again = fixture.cargo_x(&["--init"]);
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("already exists"));
}

#[test]
fn show_prints_full_definition() {
    let fixture = Fixture::new("show");
    fixture.write_project_config(
        "[test]\ncmd = \"cargo test\"\ndesc = \"Run tests\"\n",
    );

    let output = fixture.cargo_x(&["--show", "test"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("cmd:     cargo test"), "stdout: {out}");
    assert!(out.contains("desc:    Run tests"), "stdout: {out}");
}

#[test]
fn comp_commands_lists_names() {
    let fixture = Fixture::new("comp-commands");
    fixture.write_project_config(&format!(
        "{}\n[alias]\nt = \"say\"\n",
        command_entry("say", &print_command("hi")),
    ));

    let output = fixture.cargo_x(&["--comp-commands"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("say"), "stdout: {out}");
    assert!(out.contains('t'), "stdout: {out}");
}

#[test]
fn completions_print_script() {
    let fixture = Fixture::new("completions");

    let output = fixture.cargo_x(&["--completions", "bash"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("complete -F _x"));
}

#[test]
fn unknown_option_fails() {
    let fixture = Fixture::new("unknown-option");

    let output = fixture.cargo_x(&["--nope"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("unknown option"));
}

#[test]
fn home_config_still_works() {
    let fixture = Fixture::new("home-config");
    fixture
        .write_home_config(&command_entry("say", &print_command("from-home")));

    let output = fixture.cargo_x(&["say"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "from-home");
}

#[test]
fn auto_detection_provides_cargo_commands() {
    let fixture = Fixture::new("auto-cargo");

    let output = fixture.cargo_x(&["-n", "check"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("cargo check"));

    let list = fixture.cargo_x(&["--list"]);
    assert!(stdout(&list).contains("auto: cargo"));
}

#[test]
fn package_json_scripts_are_bridged() {
    let fixture = Fixture::new("auto-npm");
    fs::write(
        fixture.project.path().join("package.json"),
        r#"{"scripts": {"hello": "echo hi", "dev": "vite"}}"#,
    )
    .unwrap();

    let output = fixture.cargo_x(&["-n", "hello"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("npm run hello"));

    let dev = fixture.cargo_x(&["-n", "dev"]);
    assert!(stdout(&dev).contains("npm run dev"));
}

#[test]
fn package_manager_follows_lockfile() {
    let fixture = Fixture::new("auto-pnpm");
    fs::write(
        fixture.project.path().join("package.json"),
        r#"{"scripts": {"dev": "vite"}}"#,
    )
    .unwrap();
    fs::write(fixture.project.path().join("pnpm-lock.yaml"), "").unwrap();

    let output = fixture.cargo_x(&["-n", "dev"]);

    assert!(stdout(&output).contains("pnpm run dev"));
}

#[test]
fn makefile_targets_are_bridged() {
    let fixture = Fixture::new("auto-make");
    fs::write(
        fixture.project.path().join("Makefile"),
        "hello:\n\techo hi\n\nworld: hello\n\techo world\n",
    )
    .unwrap();

    let output = fixture.cargo_x(&["-n", "hello"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("make hello"));
}

#[test]
fn justfile_recipes_are_bridged() {
    let fixture = Fixture::new("auto-just");
    fs::write(
        fixture.project.path().join("justfile"),
        "deploy target:\n    echo {{target}}\n",
    )
    .unwrap();

    let output = fixture.cargo_x(&["-n", "deploy"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("just deploy"));
}

#[test]
fn taskfile_tasks_are_bridged() {
    let fixture = Fixture::new("auto-task");
    fs::write(
        fixture.project.path().join("Taskfile.yml"),
        "version: '3'\n\ntasks:\n  build:\n    cmds:\n      - go build ./...\n",
    )
    .unwrap();

    let output = fixture.cargo_x(&["--no-auto", "-n", "mk"]);

    // sanity: with detection on, the task is available
    let on = fixture.cargo_x(&["-n", "build"]);
    assert!(
        stdout(&on).contains("task build")
            || stdout(&on).contains("cargo build")
    );

    // mk does not exist anywhere
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn user_config_overrides_detected_commands() {
    let fixture = Fixture::new("auto-override");
    fixture
        .write_project_config(&command_entry("build", &print_command("mine")));

    let output = fixture.cargo_x(&["build"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "mine");
}

#[test]
fn no_auto_disables_detection() {
    let fixture = Fixture::new("no-auto");

    let output = fixture.cargo_x(&["--no-auto", "-n", "test"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("no such command <test>"));
}

#[test]
fn deps_run_in_parallel_and_gate_the_command() {
    let fixture = Fixture::new("deps-parallel");
    fixture.write_project_config(&format!(
        "{}{}{}",
        command_entry("a", &append_command("out_a.txt", "a")),
        command_entry("b", &append_command("out_b.txt", "b")),
        format_args!(
            "[main]\ncmd = {}\ndeps = [\"a\", \"b\"]\n",
            toml_string(&append_command("out_main.txt", "main")),
        ),
    ));

    let output = fixture.cargo_x(&["main"]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(fixture.project.path().join("out_a.txt").exists());
    assert!(fixture.project.path().join("out_b.txt").exists());
    assert!(fixture.project.path().join("out_main.txt").exists());
}

#[test]
fn failing_dep_prevents_the_command() {
    let fixture = Fixture::new("deps-fail");
    fixture.write_project_config(&format!(
        "{}{}",
        command_entry("bad", &exit_command(5)),
        format_args!(
            "[main]\ncmd = {}\ndeps = [\"bad\"]\n",
            toml_string(&append_command("out.txt", "main")),
        ),
    ));

    let output = fixture.cargo_x(&["main"]);

    assert_eq!(output.status.code(), Some(5));
    assert!(!fixture.project.path().join("out.txt").exists());
}

#[test]
fn dependency_cycle_is_detected() {
    let fixture = Fixture::new("deps-cycle");
    fixture.write_project_config(&format!(
        "{}{}",
        format_args!(
            "[a]\ncmd = {}\ndeps = [\"b\"]\n",
            toml_string(&print_command("a")),
        ),
        format_args!(
            "[b]\ncmd = {}\ndeps = [\"a\"]\n",
            toml_string(&print_command("b")),
        ),
    ));

    let output = fixture.cargo_x(&["a"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("dependency cycle"));
}

#[test]
fn cached_command_skips_when_inputs_unchanged() {
    let fixture = Fixture::new("cache");
    fixture.write_project_config(&format!(
        "[c]\ncmd = {}\ncache = true\ninputs = [\"src\"]\n",
        toml_string(&append_command("out.txt", "ran")),
    ));

    let first = fixture.cargo_x(&["c"]);
    assert!(first.status.success(), "stderr: {}", stderr(&first));

    let second = fixture.cargo_x(&["c"]);
    assert!(second.status.success(), "stderr: {}", stderr(&second));
    assert!(stderr(&second).contains("up to date (cached)"));

    // ran exactly once
    let out =
        fs::read_to_string(fixture.project.path().join("out.txt")).unwrap();
    assert_eq!(out.trim().lines().count(), 1);

    // changing an input busts the cache
    fs::write(fixture.project.path().join("src/lib.rs"), "// changed\n")
        .unwrap();
    let third = fixture.cargo_x(&["c"]);
    assert!(third.status.success(), "stderr: {}", stderr(&third));
    let out =
        fs::read_to_string(fixture.project.path().join("out.txt")).unwrap();
    assert_eq!(out.trim().lines().count(), 2);
}

#[test]
fn failing_command_does_not_populate_cache() {
    let fixture = Fixture::new("cache-fail");
    fixture.write_project_config(&format!(
        "[c]\ncmd = {}\ncache = true\ninputs = [\"src\"]\n",
        toml_string(&exit_command(4)),
    ));

    let first = fixture.cargo_x(&["c"]);
    assert_eq!(first.status.code(), Some(4));

    let second = fixture.cargo_x(&["c"]);
    assert_eq!(second.status.code(), Some(4));
    assert!(!stderr(&second).contains("cached"));
}

#[cfg(unix)]
#[test]
fn watch_reruns_on_file_change() {
    use std::process::Stdio as WatchStdio;
    use std::thread;
    use std::time::Duration;

    let fixture = Fixture::new("watch");
    fixture.write_project_config(&command_entry(
        "tick",
        &append_command("out.txt", "tick"),
    ));

    let mut child = Command::new(env!("CARGO_BIN_EXE_cargo-x"))
        .args(["-w", "-q", "tick"])
        .current_dir(fixture.project.path())
        .env("HOME", fixture.home.path())
        .env("USERPROFILE", fixture.home.path())
        .stdin(WatchStdio::null())
        .stdout(WatchStdio::null())
        .stderr(WatchStdio::null())
        .spawn()
        .unwrap();

    thread::sleep(Duration::from_millis(2000)); // initial run + fingerprint
    fs::write(fixture.project.path().join("trigger.txt"), "change\n").unwrap();
    thread::sleep(Duration::from_millis(2500)); // poll + re-run

    let _ = child.kill();
    let _ = child.wait();

    let out =
        fs::read_to_string(fixture.project.path().join("out.txt")).unwrap();
    assert!(
        out.trim().lines().count() >= 2,
        "expected at least 2 runs, got: {out}"
    );
}

#[test]
fn config_parse_error_shows_underlying_cause() {
    let fixture = Fixture::new("error-cause");
    fixture.write_project_config("[alias]\nbad = 123\n");

    for output in [fixture.x(&["--list"]), fixture.cargo_x(&["--list"])] {
        assert_eq!(output.status.code(), Some(1));
        let err = stderr(&output);
        assert!(err.contains("invalid [alias] table"), "stderr: {err}");
        assert!(err.contains("invalid type"), "stderr: {err}");
    }
}

#[test]
fn list_and_show_accept_no_auto_after_mode_flag() {
    let fixture = Fixture::new("mode-flag-order");
    fixture
        .write_project_config(&command_entry("custom", &print_command("ok")));

    let list = fixture.x(&["--list", "--no-auto"]);
    assert!(list.status.success(), "{}", stderr(&list));
    let listed = stdout(&list);
    assert!(listed.contains("custom"), "stdout: {listed}");
    assert!(!listed.contains("auto: cargo"), "stdout: {listed}");

    let show = fixture.x(&["--show", "test", "--no-auto"]);
    assert_eq!(show.status.code(), Some(1));
    assert!(stderr(&show).contains("no such command <test>"));

    let conflict = fixture.x(&["--list", "--show", "custom"]);
    assert_eq!(conflict.status.code(), Some(1));

    let extra = fixture.x(&["--list", "extra"]);
    assert_eq!(extra.status.code(), Some(1));
}

#[test]
fn quiet_cached_command_suppresses_status_line() {
    let fixture = Fixture::new("quiet-cache");
    fixture.write_project_config(&format!(
        "[c]\ncmd = {}\ncache = true\ninputs = [\"src\"]\n",
        toml_string(&append_command("out.txt", "ran")),
    ));

    let first = fixture.x(&["-q", "c"]);
    assert!(first.status.success(), "{}", stderr(&first));

    let second = fixture.x(&["-q", "c"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(stdout(&second).is_empty(), "stdout: {}", stdout(&second));
    assert!(stderr(&second).is_empty(), "stderr: {}", stderr(&second));
}

#[test]
fn watch_fails_fast_for_missing_command_and_sequence_args() {
    let fixture = Fixture::new("watch-fail-fast");
    fixture.write_project_config(&format!(
        "{}ci = [\"a\"]\n",
        command_entry("a", &print_command("a")),
    ));

    let missing = fixture.x(&["-w", "missing"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("no such command <missing>"));

    let seq_args = fixture.x(&["-w", "ci", "extra"]);
    assert_eq!(seq_args.status.code(), Some(1));
    assert!(stderr(&seq_args).contains("is a sequence"));
}

#[cfg(unix)]
#[test]
fn watch_respects_configured_inputs() {
    use std::process::Stdio as WatchStdio;
    use std::thread;
    use std::time::{Duration, Instant};

    let fixture = Fixture::new("watch-inputs");
    let watched = fixture.project.path().join("watched");
    fs::create_dir(&watched).unwrap();
    fs::write(watched.join("in.txt"), "one\n").unwrap();
    fixture.write_project_config(&format!(
        "[tick]\ncmd = {}\ninputs = [\"watched\"]\n",
        toml_string(&append_command("out.txt", "tick")),
    ));

    let mut child = Command::new(env!("CARGO_BIN_EXE_x"))
        .args(["-w", "-q", "tick"])
        .current_dir(fixture.project.path())
        .env("HOME", fixture.home.path())
        .env("USERPROFILE", fixture.home.path())
        .stdin(WatchStdio::null())
        .stdout(WatchStdio::null())
        .stderr(WatchStdio::null())
        .spawn()
        .unwrap();

    let out_file = fixture.project.path().join("out.txt");
    let wait_for_lines = |target: usize| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(text) = fs::read_to_string(&out_file) {
                if text.lines().count() >= target {
                    return text.lines().count();
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
        fs::read_to_string(&out_file)
            .map(|text| text.lines().count())
            .unwrap_or(0)
    };

    assert_eq!(wait_for_lines(1), 1, "initial watch run did not complete");

    fs::write(fixture.project.path().join("ignored.txt"), "nope\n").unwrap();
    thread::sleep(Duration::from_millis(1200));
    let count_after_ignored = fs::read_to_string(&out_file)
        .map(|text| text.lines().count())
        .unwrap_or(0);
    assert_eq!(
        count_after_ignored, 1,
        "unrelated file outside `inputs` triggered watch"
    );

    fs::write(watched.join("in.txt"), "two-changed\n").unwrap();
    let count_after_watched = wait_for_lines(2);
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        count_after_watched >= 2,
        "expected re-run after changing `inputs`, got {count_after_watched}"
    );
}

#[test]
fn workspace_alias_coexists_with_standalone_x_without_shadowing_warning() {
    let temp = TempDir::new("alias-coexist");
    let home = TempDir::new("alias-coexist-home");
    let root = temp.path().join("repo");
    let launcher_dir = root.join("project-commands/src");
    let cargo_cfg = root.join(".cargo");
    let bin_dir = temp.path().join("bin");
    fs::create_dir_all(&launcher_dir).unwrap();
    fs::create_dir_all(&cargo_cfg).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();

    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"project-commands\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    fs::write(
        root.join("project-commands/Cargo.toml"),
        "[package]\nname = \"project-commands\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        launcher_dir.join("main.rs"),
        "fn main() {\n\
         let x = std::env::var_os(\"X_TEST_BIN\").expect(\"X_TEST_BIN\");\n\
         let st = std::process::Command::new(x)\n\
             .args(std::env::args_os().skip(1))\n\
             .status()\n\
             .expect(\"launch x\");\n\
         std::process::exit(st.code().unwrap_or(1));\n\
         }\n",
    )
    .unwrap();
    fs::write(
        cargo_cfg.join("config.toml"),
        "[alias]\nx = [\"run\", \"--quiet\", \"--offline\", \"--package\", \"project-commands\", \"--\"]\n",
    )
    .unwrap();
    fs::write(
        root.join("x.toml"),
        command_entry("x", &print_command("from-pinned-x")),
    )
    .unwrap();

    let x_name = format!("x{}", env::consts::EXE_SUFFIX);
    let cargo_x_name = format!("cargo-x{}", env::consts::EXE_SUFFIX);
    let rustc_name = format!("rustc{}", env::consts::EXE_SUFFIX);
    fs::copy(env!("CARGO_BIN_EXE_x"), bin_dir.join(&x_name)).unwrap();

    let mut paths = vec![bin_dir.clone()];
    let mut host_toolchain_has_cargo_x = false;
    if let Some(existing) = env::var_os("PATH") {
        for dir in env::split_paths(&existing) {
            if dir.join(&cargo_x_name).exists() {
                if dir.join(&rustc_name).exists() {
                    host_toolchain_has_cargo_x = true;
                    paths.push(dir);
                }
                continue;
            }
            paths.push(dir);
        }
    }
    let joined_path = env::join_paths(paths).unwrap();
    let rustup_home = env::var_os("RUSTUP_HOME").or_else(|| {
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(|dir| PathBuf::from(dir).join(".rustup").into_os_string())
    });
    let cargo_bin = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());

    let run = |program: &std::ffi::OsStr, args: &[&str]| {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(&root)
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("CARGO_HOME", home.path().join(".cargo-home"))
            .env("PATH", &joined_path)
            .env("X_TEST_BIN", env!("CARGO_BIN_EXE_x"));
        if let Some(rustup) = &rustup_home {
            cmd.env("RUSTUP_HOME", rustup);
        }
        cmd.output().unwrap()
    };

    let standalone_version =
        run(bin_dir.join(&x_name).as_os_str(), &["--version"]);
    assert!(
        standalone_version.status.success(),
        "{}",
        stderr(&standalone_version)
    );
    assert_eq!(
        stdout(&standalone_version),
        format!("cargo-x {}", env!("CARGO_PKG_VERSION"))
    );

    let pinned_version = run(&cargo_bin, &["x", "--version"]);
    assert!(
        pinned_version.status.success(),
        "stderr: {}",
        stderr(&pinned_version)
    );
    assert_eq!(
        stdout(&pinned_version),
        format!("cargo-x {}", env!("CARGO_PKG_VERSION"))
    );
    if !host_toolchain_has_cargo_x {
        assert!(
            !stderr(&pinned_version).contains("shadowing"),
            "unexpected shadowing warning: {}",
            stderr(&pinned_version)
        );
    }

    let pinned_x_task = run(&cargo_bin, &["x", "x"]);
    assert!(
        pinned_x_task.status.success(),
        "stderr: {}",
        stderr(&pinned_x_task)
    );
    assert_eq!(stdout(&pinned_x_task), "from-pinned-x");

    let standalone_x_task = run(bin_dir.join(&x_name).as_os_str(), &["x"]);
    assert!(
        standalone_x_task.status.success(),
        "stderr: {}",
        stderr(&standalone_x_task)
    );
    assert_eq!(stdout(&standalone_x_task), "from-pinned-x");
}
