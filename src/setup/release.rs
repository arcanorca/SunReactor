//! The GitHub release the widget comes from: versions, downloads, checksums
//! and safe unpacking.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context as _};

use super::sys::{Cmd, Ctx};

pub(super) const REPO: &str = "arcanorca/SunReactor";

pub(super) struct Release {
    pub tag: String,
    /// Where `install.sh` left `SHA256SUMS` and `ABI-METADATA`, already checked.
    pub manifests: Option<PathBuf>,
}

/// The version a tag names, safe to use in file names and URLs.
pub(super) fn normalize(tag: &str) -> anyhow::Result<&str> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let mut chars = version.chars();
    ensure!(
        chars.next().is_some_and(char::is_alphanumeric)
            && chars.all(|c| c.is_alphanumeric() || matches!(c, '.' | '+' | '-')),
        "Invalid release tag: {tag}"
    );
    Ok(version)
}

/// The numeric components of a dotted version.
pub(super) fn parts(version: &str) -> Option<Vec<u64>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

pub(super) fn version_at_least(required: &str, actual: &str) -> bool {
    let (Some(mut required), Some(mut actual)) = (parts(required), parts(actual)) else {
        return false;
    };
    let length = required.len().max(actual.len());
    required.resize(length, 0);
    actual.resize(length, 0);
    actual >= required
}

pub(super) fn fetch(ctx: &Ctx, url: &str, to: &Path) -> bool {
    ctx.ok(&Cmd::new("curl").args(["-fsSL", url, "-o"]).args([to]))
}

fn sha256(ctx: &Ctx, file: &Path) -> anyhow::Result<String> {
    for (program, args) in [("sha256sum", &[][..]), ("shasum", &["-a", "256"][..])] {
        if ctx.runner.find(program).is_none() {
            continue;
        }
        let out = ctx.run(&Cmd::new(program).args(args).args([file]))?;
        if let Some(sum) = out.stdout.split_whitespace().next() {
            return Ok(sum.trim_start_matches('\\').to_string());
        }
    }
    bail!("No SHA-256 utility (sha256sum or shasum) is available.")
}

impl Release {
    /// Panics never: the tag was checked when the options were read.
    pub fn version(&self) -> &str {
        self.tag.strip_prefix('v').unwrap_or(&self.tag)
    }

    pub fn download(&self, ctx: &Ctx, asset: &str, to: &Path) -> bool {
        let url = format!(
            "https://github.com/{REPO}/releases/download/{}/{asset}",
            self.tag
        );
        fetch(ctx, &url, to)
    }

    /// A manifest, from `install.sh` or downloaded now.
    fn manifest(&self, ctx: &Ctx, work: &Path, name: &str) -> Option<String> {
        let path = if let Some(dir) = &self.manifests {
            dir.join(name)
        } else {
            let path = work.join(name);
            if !path.is_file() && !self.download(ctx, name, &path) {
                return None;
            }
            path
        };
        fs::read_to_string(path).ok()
    }

    /// The oldest Qt the release's widget `archive` loads with.
    pub fn widget_qt_floor(&self, ctx: &Ctx, work: &Path, archive: &str) -> Option<String> {
        let metadata = self.manifest(ctx, work, "ABI-METADATA")?;
        // A manifest setup downloaded itself is checked like any asset.
        if self.manifests.is_none() {
            self.verify(ctx, work, &work.join("ABI-METADATA"), "ABI-METADATA")
                .map_err(|e| ctx.error(&format!("{e:#}")))
                .ok()?;
        }
        metadata.lines().find_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next() == Some(archive))
                .then(|| fields.nth(1).map(str::to_string))
                .flatten()
        })
    }

    pub fn verify(&self, ctx: &Ctx, work: &Path, file: &Path, asset: &str) -> anyhow::Result<()> {
        let sums = self
            .manifest(ctx, work, "SHA256SUMS")
            .context("Checksum manifest download failed; nothing was installed.")?;
        let expected = sums
            .lines()
            .find_map(|line| {
                let mut fields = line.split_whitespace();
                let sum = fields.next()?;
                let name = fields.next()?;
                (name.strip_prefix('*').unwrap_or(name) == asset).then_some(sum)
            })
            .with_context(|| {
                format!("Checksum manifest does not contain the downloaded artifact: {asset}")
            })?;
        let actual = sha256(ctx, file)?;
        ensure!(
            actual == expected,
            "SHA-256 mismatch for {asset} (expected {expected}, got {actual})."
        );
        ctx.success(&format!("SHA-256 verified for {asset}."));
        Ok(())
    }
}

/// Rejects links and paths that could escape the extraction directory.
pub(super) fn check_members(ctx: &Ctx, archive: &Path) -> anyhow::Result<()> {
    let out = ctx.run(&Cmd::new("tar").args(["tvzf"]).args([archive]))?;
    ensure!(
        out.success(),
        "Could not inspect the downloaded widget archive."
    );
    for line in out.stdout.lines().filter(|l| !l.is_empty()) {
        let member = line.rsplit(' ').next().unwrap_or_default();
        ensure!(
            !line.starts_with(['l', 'h']),
            "Unexpected link entry in Plasma widget archive: {member}"
        );
        ensure!(
            !member.starts_with('/') && !member.split('/').any(|part| part == ".."),
            "Unexpected or unsafe widget archive member: {member}"
        );
    }
    Ok(())
}

pub(super) fn extract(ctx: &Ctx, archive: &Path, into: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(into)?;
    ensure!(
        ctx.ok(&Cmd::new("tar")
            .args(["xzf"])
            .args([archive])
            .args(["-C"])
            .args([into])),
        "Could not extract {}.",
        archive.display()
    );
    Ok(())
}
