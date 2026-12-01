use super::meta::{self, Location};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const ARGS_PLACEHOLDER: &str = "{{args}}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandKind {
    /// A single shell command template.
    Shell(String),
    /// A program and its literal argument templates.
    Exec { program: String, args: Vec<String> },
    /// A sequence of other command names, run in order, stop on failure.
    Seq(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Command {
    pub kind: CommandKind,
    pub desc: Option<String>,
    pub env: BTreeMap<String, String>,
    /// Working directory, relative to the config file that defined it.
    pub cwd: Option<String>,
    pub confirm: bool,
    /// Dependencies run in parallel before this command.
    pub deps: Vec<String>,
    /// Skip re-running when inputs have not changed.
    pub cache: bool,
    /// Files/dirs that fingerprint the cache (default: whole project dir).
    pub inputs: Option<Vec<String>>,
    /// Human-readable label of where this command was defined.
    pub source: String,
    /// Directory of the config file that defined this command.
    pub base_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Alias {
    pub target: String,
    pub source: String,
}

#[derive(Debug, Default)]
pub struct Xconf {
    pub commands: BTreeMap<String, Command>,
    pub aliases: BTreeMap<String, Alias>,
}

impl Xconf {
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.aliases.is_empty()
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawDef {
    /// `test = "cargo test"`
    Simple(String),
    /// `ci = ["lint", "test"]`
    Seq(Vec<String>),
    /// `[test]` table with fields.
    Detailed(RawDetailed),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawCommand {
    Shell(String),
    Exec(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDetailed {
    cmd: Option<RawCommand>,
    seq: Option<Vec<String>>,
    desc: Option<String>,
    env: Option<BTreeMap<String, String>>,
    cwd: Option<String>,
    confirm: Option<bool>,
    deps: Option<Vec<String>>,
    cache: Option<bool>,
    inputs: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Cargo {
    package: Option<Package>,
    workspace: Option<Package>,
}

#[derive(Deserialize)]
struct Package {
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
struct Metadata {
    x: Option<toml::value::Table>,
}

fn read_file(path: &Path) -> Result<String> {
    fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))
}

fn parse_detailed(d: RawDetailed, key: &str, source: &str) -> Result<Command> {
    let kind = match (d.cmd, d.seq) {
        (Some(RawCommand::Shell(cmd)), None) => CommandKind::Shell(cmd),
        (Some(RawCommand::Exec(argv)), None) => {
            let mut argv = argv.into_iter();
            let program = argv
                .next()
                .filter(|program| !program.is_empty() && !program.contains(ARGS_PLACEHOLDER))
                .with_context(|| format!("command `{key}` in {source} needs a literal program as the first `cmd` array item"))?;
            let args: Vec<_> = argv.collect();
            if args.iter().any(|arg| {
                arg.contains(ARGS_PLACEHOLDER) && arg != ARGS_PLACEHOLDER
            }) {
                bail!("command `{key}` in {source} requires `{ARGS_PLACEHOLDER}` to occupy a whole `cmd` array item");
            }
            CommandKind::Exec { program, args }
        }
        (None, Some(seq)) => {
            if seq.is_empty() {
                bail!("command `{key}` in {source} is an empty sequence");
            }
            CommandKind::Seq(seq)
        }
        _ => bail!(
            "command `{key}` in {source} needs exactly one of `cmd` or `seq`"
        ),
    };
    Ok(Command {
        kind,
        desc: d.desc,
        env: d.env.unwrap_or_default(),
        cwd: d.cwd,
        confirm: d.confirm.unwrap_or(false),
        deps: d.deps.unwrap_or_default(),
        cache: d.cache.unwrap_or(false),
        inputs: d.inputs,
        source: source.to_string(),
        base_dir: None,
    })
}

fn parse_table(
    mut table: toml::value::Table,
    source: &str,
    base_dir: Option<PathBuf>,
    conf: &mut Xconf,
) -> Result<()> {
    // A table at this key defines shortcuts. A string or sequence defines a task.
    let aliases = match table.remove("alias") {
        Some(value @ toml::Value::Table(_)) => value
            .try_into()
            .with_context(|| format!("invalid [alias] table in {source}"))?,
        Some(task) => {
            table.insert("alias".into(), task);
            BTreeMap::new()
        }
        None => BTreeMap::new(),
    };

    for (key, value) in table {
        let raw: RawDef = value
            .try_into()
            .with_context(|| format!("invalid command `{key}` in {source}"))?;

        let mut command = match raw {
            RawDef::Simple(cmd) => Command {
                kind: CommandKind::Shell(cmd),
                desc: None,
                env: BTreeMap::new(),
                cwd: None,
                confirm: false,
                deps: Vec::new(),
                cache: false,
                inputs: None,
                source: source.to_string(),
                base_dir: None,
            },
            RawDef::Seq(seq) => {
                if seq.is_empty() {
                    bail!("command `{key}` in {source} is an empty sequence");
                }
                Command {
                    kind: CommandKind::Seq(seq),
                    desc: None,
                    env: BTreeMap::new(),
                    cwd: None,
                    confirm: false,
                    deps: Vec::new(),
                    cache: false,
                    inputs: None,
                    source: source.to_string(),
                    base_dir: None,
                }
            }
            RawDef::Detailed(d) => parse_detailed(d, &key, source)?,
        };

        command.base_dir.clone_from(&base_dir);
        conf.aliases.remove(&key);
        conf.commands.insert(key, command);
    }
    // Apply shortcuts last so they win within a single source as well.
    for (name, target) in aliases {
        conf.commands.remove(&name);
        conf.aliases.insert(
            name,
            Alias {
                target,
                source: source.to_string(),
            },
        );
    }
    Ok(())
}

fn load_x_file(path: &Path, source: &str, conf: &mut Xconf) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }

    let table: toml::value::Table = toml::from_str(&read_file(path)?)
        .with_context(|| format!("failed to parse {}", path.display()))?;

    parse_table(table, source, path.parent().map(Path::to_path_buf), conf)
}

fn load_cargo_metadata(
    root: &Path,
    workspace: bool,
    conf: &mut Xconf,
) -> Result<()> {
    let path = root.join("Cargo.toml");
    if !path.exists() {
        return Ok(());
    }

    let cargo_toml: Cargo = toml::from_str(&read_file(&path)?)
        .with_context(|| format!("failed to parse {}", path.display()))?;

    let (section, source) = if workspace {
        (cargo_toml.workspace, "Cargo.toml [workspace.metadata.x]")
    } else {
        (cargo_toml.package, "Cargo.toml [package.metadata.x]")
    };
    let table = section
        .and_then(|package| package.metadata)
        .and_then(|metadata| metadata.x);

    if let Some(table) = table {
        parse_table(table, source, Some(root.to_path_buf()), conf)?;
    }

    Ok(())
}

/// Merge configs from the home directory and the given project root.
/// Kept separate from `get` so unit tests do not depend on the cwd.
#[cfg(test)]
fn get_from(home_dir: Option<&Path>, root: Option<&Path>) -> Result<Xconf> {
    let mut conf = Xconf::default();

    if let Some(home_dir) = home_dir {
        load_x_file(&home_dir.join(".x.toml"), "~/.x.toml", &mut conf)?;
    }

    if let Some(root) = root {
        let x_path = root.join("x.toml");
        load_x_file(&x_path, &x_path.display().to_string(), &mut conf)?;
    }

    Ok(conf)
}

/// Load all configuration sources. Later sources override earlier ones
/// when the same command key is used:
///
/// 0. auto-detected commands (when `auto_detect` is on)
/// 1. `~/.x.toml`
/// 2. `[workspace.metadata.x]` in the workspace manifest
/// 3. workspace root `x.toml` and root package metadata (when in a member)
/// 4. other `x.toml` files up to the cwd (nearest wins)
/// 5. `[package.metadata.x]` in the current package manifest (or the
///    current directory's manifest when Cargo is unavailable)
pub fn get(auto_detect: bool) -> Result<Xconf> {
    #[cfg(not(windows))]
    let home_dir = dirs::home_dir();
    #[cfg(windows)]
    let home_dir = env::var_os("USERPROFILE")
        .filter(|profile| !profile.is_empty())
        .map(PathBuf::from)
        .or_else(dirs::home_dir);
    let location = meta::root(false)?;
    let root = match &location {
        Location::Found(root) => Some(root.as_path()),
        _ => None,
    };
    let workspace = match root {
        Some(root) => Some(match meta::root(true)? {
            Location::Found(workspace) => workspace,
            _ => root.to_path_buf(),
        }),
        None => None,
    };
    let workspace_canon = workspace
        .as_deref()
        .and_then(|dir| fs::canonicalize(dir).ok());
    let cwd = env::current_dir().ok();

    // Layer 0: zero-config detection
    let mut conf = match (auto_detect, &cwd) {
        (true, Some(cwd)) => super::detect::detect(root, cwd),
        _ => Xconf::default(),
    };

    if let Some(home_dir) = &home_dir {
        load_x_file(&home_dir.join(".x.toml"), "~/.x.toml", &mut conf)?;
    }

    if let Some(workspace) = &workspace {
        load_cargo_metadata(workspace, true, &mut conf)?;
        let path = workspace.join("x.toml");
        load_x_file(&path, &path.display().to_string(), &mut conf)?;
        let same_package = root == Some(workspace.as_path())
            || workspace_canon.as_ref().is_some_and(|canonical| {
                root.and_then(|dir| fs::canonicalize(dir).ok()).as_ref()
                    == Some(canonical)
            });
        if !same_package {
            load_cargo_metadata(workspace, false, &mut conf)?;
        }
    }

    // Walk up from the cwd, collecting x.toml files below the workspace root
    // (or all the way up when outside a cargo project). Nearest file wins.
    if let Some(cwd) = &cwd {
        let mut chain: Vec<PathBuf> = Vec::new();
        let mut dir = Some(cwd.as_path());
        while let Some(d) = dir {
            let at_workspace = workspace.as_deref() == Some(d)
                || workspace_canon.as_deref().is_some_and(|ws| {
                    fs::canonicalize(d).ok().as_deref() == Some(ws)
                });
            if at_workspace {
                break; // workspace x.toml already loaded above
            }
            let candidate = d.join("x.toml");
            if candidate.exists() {
                chain.push(candidate);
            }
            dir = d.parent();
        }
        for path in chain.iter().rev() {
            load_x_file(path, &path.display().to_string(), &mut conf)?;
        }
    }

    let package = match location {
        Location::CargoUnavailable => cwd.as_deref(),
        _ => root,
    };
    if let Some(package) = package {
        load_cargo_metadata(package, false, &mut conf)?;
    }

    Ok(conf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!(
            "cargo-x-test-{}-{label}-{nanos}",
            std::process::id()
        ))
    }

    fn shell(cmd: &Command) -> Option<&str> {
        match &cmd.kind {
            CommandKind::Shell(cmd) => Some(cmd),
            CommandKind::Exec { .. } | CommandKind::Seq(_) => None,
        }
    }

    #[test]
    fn rejects_ambiguous_array_commands() {
        for (array, expected) in [
            ("[]", "literal program"),
            (r#"[""]"#, "literal program"),
            (r#"["{{args}}"]"#, "literal program"),
            (
                r#"["cargo", "--option={{args}}"]"#,
                "whole `cmd` array item",
            ),
        ] {
            let table =
                toml::from_str(&format!("[task]\ncmd = {array}")).unwrap();
            let error = parse_table(table, "test", None, &mut Xconf::default())
                .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn merges_configs_with_local_precedence() {
        let home = temp_dir("home");
        let root = temp_dir("root");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&root).unwrap();
        fs::write(home.join(".x.toml"), "shared = \"home\"\nhome = \"yes\"\n")
            .unwrap();
        fs::write(root.join("x.toml"), "shared = \"local\"\nlocal = \"yes\"\n")
            .unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[package.metadata.x]\nshared = \"cargo\"\ncargo = \"yes\"\n",
        )
        .unwrap();

        // project metadata is loaded after x.toml in `get`, simulate here
        let mut conf = get_from(Some(&home), Some(&root)).unwrap();
        load_cargo_metadata(&root, false, &mut conf).unwrap();

        assert_eq!(conf.commands.get("shared").and_then(shell), Some("cargo"));
        assert_eq!(conf.commands.get("home").and_then(shell), Some("yes"));
        assert_eq!(conf.commands.get("local").and_then(shell), Some("yes"));
        assert_eq!(conf.commands.get("cargo").and_then(shell), Some("yes"));

        fs::remove_dir_all(home).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_detailed_command() {
        let home = temp_dir("detailed");
        fs::create_dir_all(&home).unwrap();
        fs::write(
            home.join(".x.toml"),
            "[test]\ncmd = \"cargo test\"\ndesc = \"Run tests\"\nconfirm = true\ncwd = \"sub\"\n\n[test.env]\nRUST_LOG = \"debug\"\n",
        )
        .unwrap();

        let conf = get_from(Some(&home), None).unwrap();
        let cmd = conf.commands.get("test").unwrap();

        assert_eq!(shell(cmd), Some("cargo test"));
        assert_eq!(cmd.desc.as_deref(), Some("Run tests"));
        assert!(cmd.confirm);
        assert_eq!(cmd.cwd.as_deref(), Some("sub"));
        assert_eq!(cmd.env.get("RUST_LOG").map(String::as_str), Some("debug"));

        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn parses_sequence_and_alias() {
        let home = temp_dir("seq");
        fs::create_dir_all(&home).unwrap();
        fs::write(
            home.join(".x.toml"),
            "lint = \"cargo clippy\"\ntest = \"cargo test\"\nci = [\"lint\", \"test\"]\n\n[alias]\nt = \"test\"\n",
        )
        .unwrap();

        let conf = get_from(Some(&home), None).unwrap();

        assert_eq!(
            conf.commands.get("ci").map(|c| &c.kind),
            Some(&CommandKind::Seq(vec![
                "lint".to_string(),
                "test".to_string()
            ]))
        );
        assert_eq!(
            conf.aliases.get("t").map(|a| a.target.as_str()),
            Some("test")
        );

        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn rejects_detailed_without_cmd_or_seq() {
        let home = temp_dir("invalid");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join(".x.toml"), "[bad]\ndesc = \"nothing to run\"\n")
            .unwrap();

        let err = get_from(Some(&home), None).unwrap_err();

        assert!(err.to_string().contains("exactly one of `cmd` or `seq`"));

        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn parses_x_and_non_table_alias_tasks_and_enforces_precedence() {
        let home = temp_dir("alias-compat-home");
        let root = temp_dir("alias-compat-root");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&root).unwrap();

        // Case 1: home `x` and `alias` string tasks survive `[alias]` in root,
        // while same-source `[alias]` wins over `a`/`z` and cross-source `from_home`
        // alias overrides home `from_home` command, and root `taken_by_cmd`
        // command overrides home `taken_by_cmd` alias.
        fs::write(
            home.join(".x.toml"),
            "x = \"echo home-x\"\nalias = \"echo home-alias\"\nfrom_home = \"echo h\"\n",
        )
        .unwrap();
        fs::write(
            root.join("x.toml"),
            "taken_by_cmd = \"echo root-cmd\"\na = \"echo a\"\nz = \"echo z\"\n\n[alias]\nt = \"taken_by_cmd\"\na = \"taken_by_cmd\"\nz = \"taken_by_cmd\"\nfrom_home = \"taken_by_cmd\"\n",
        )
        .unwrap();

        let conf = get_from(Some(&home), Some(&root)).unwrap();
        assert_eq!(conf.commands.get("x").and_then(shell), Some("echo home-x"));
        assert_eq!(
            conf.commands.get("alias").and_then(shell),
            Some("echo home-alias")
        );
        assert_eq!(
            conf.commands.get("taken_by_cmd").and_then(shell),
            Some("echo root-cmd")
        );
        assert!(!conf.aliases.contains_key("taken_by_cmd"));
        assert!(!conf.commands.contains_key("from_home"));
        assert_eq!(
            conf.aliases.get("from_home").map(|a| a.target.as_str()),
            Some("taken_by_cmd")
        );
        for name in ["a", "z"] {
            assert!(!conf.commands.contains_key(name));
            assert_eq!(
                conf.aliases.get(name).map(|a| a.target.as_str()),
                Some("taken_by_cmd")
            );
        }

        // Case 2: higher-precedence non-table `alias` and command override lower aliases.
        fs::write(
            home.join(".x.toml"),
            "from_home = \"echo h\"\n\n[alias]\ntaken_by_cmd = \"from_home\"\nalias = \"from_home\"\n",
        )
        .unwrap();
        fs::write(
            root.join("x.toml"),
            "taken_by_cmd = \"echo root-cmd\"\nalias = \"echo root-alias\"\n",
        )
        .unwrap();
        let conf = get_from(Some(&home), Some(&root)).unwrap();
        assert_eq!(
            conf.commands.get("taken_by_cmd").and_then(shell),
            Some("echo root-cmd")
        );
        assert_eq!(
            conf.commands.get("alias").and_then(shell),
            Some("echo root-alias")
        );
        assert!(!conf.aliases.contains_key("taken_by_cmd"));
        assert!(!conf.aliases.contains_key("alias"));

        // Case 3: higher-precedence `[alias]` entry named `alias` overrides home `alias` task.
        fs::write(home.join(".x.toml"), "alias = \"echo home-alias\"\n")
            .unwrap();
        fs::write(
            root.join("x.toml"),
            "local = \"echo l\"\n\n[alias]\nalias = \"local\"\n",
        )
        .unwrap();
        let conf = get_from(Some(&home), Some(&root)).unwrap();
        assert!(!conf.commands.contains_key("alias"));
        assert_eq!(
            conf.aliases.get("alias").map(|a| a.target.as_str()),
            Some("local")
        );

        // Case 4: invalid `[alias]` table still errors clearly.
        fs::write(root.join("x.toml"), "[alias]\nbad = 123\n").unwrap();
        let err = get_from(None, Some(&root)).unwrap_err();
        assert!(err.to_string().contains("invalid [alias] table"), "{err}");

        fs::remove_dir_all(home).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_unknown_detailed_field() {
        let home = temp_dir("unknown-field");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join(".x.toml"), "[bad]\ncmdd = \"typo\"\n").unwrap();

        let err = get_from(Some(&home), None).unwrap_err();

        assert!(err.to_string().contains("invalid command `bad`"));

        fs::remove_dir_all(home).unwrap();
    }
}
