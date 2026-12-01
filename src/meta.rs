use anyhow::{anyhow, bail, Context, Result};
use std::env;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;

pub fn root(workspace: bool) -> Result<Option<PathBuf>> {
    let cargo = env::var_os("CARGO");
    if let Some(configured) = &cargo {
        if configured.is_empty() {
            bail!("failed to run cargo locate-project: CARGO is empty");
        }
    }

    let mut cmd = Command::new(cargo.as_deref().unwrap_or("cargo".as_ref()));
    cmd.args(["locate-project", "--message-format", "plain"]);
    if workspace {
        cmd.arg("--workspace");
    }
    let output = match cmd.output() {
        Err(error)
            if cargo.is_none() && error.kind() == ErrorKind::NotFound =>
        {
            return Ok(None);
        }
        result => result.context("failed to run cargo locate-project")?,
    };

    if !output.status.success() {
        return Ok(None);
    }

    let manifest = String::from_utf8(output.stdout)
        .context("cargo locate-project output was not UTF-8")?;
    let manifest = manifest.trim();
    if manifest.is_empty() {
        return Ok(None);
    }

    let manifest = PathBuf::from(manifest);
    match manifest.parent() {
        Some(root) => Ok(Some(root.to_path_buf())),
        None => Err(anyhow!(
            "bad cargo locate-project output: {}",
            manifest.display()
        )),
    }
}
