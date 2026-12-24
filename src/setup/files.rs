//! Install files with rollback. Another platform gives this its own body.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::sys::Ctx;

/// Puts `content` at `destination` in one step: a sibling, then a rename.
pub(super) fn atomic_write(destination: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let parent = destination
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut name = destination.file_name().unwrap_or_default().to_os_string();
    name.push(".sunreactor-new.");
    let temporary = tempfile::Builder::new().prefix(&name).tempfile_in(parent)?;
    fs::write(temporary.path(), content)?;
    fs::set_permissions(temporary.path(), fs::Permissions::from_mode(mode))?;
    temporary.persist(destination).map_err(|e| e.error)?;
    Ok(())
}

struct Change {
    destination: PathBuf,
    before: Before,
}

/// What was at the destination.
enum Before {
    Nothing,
    File { saved: PathBuf, mode: u32 },
    Link(PathBuf),
}

/// The files this installation replaced, so they can be put back.
pub(super) struct Transaction {
    backup: tempfile::TempDir,
    changes: Vec<Change>,
}

impl Transaction {
    pub fn begin() -> io::Result<Self> {
        Ok(Self {
            backup: tempfile::Builder::new()
                .prefix("sunreactor-backup.")
                .tempdir()?,
            changes: Vec::new(),
        })
    }

    pub fn replace(
        &mut self,
        ctx: &Ctx,
        destination: &Path,
        content: &[u8],
        mode: u32,
    ) -> anyhow::Result<()> {
        ctx.checkpoint()?;
        let before = match destination.symlink_metadata() {
            Ok(found) if found.is_symlink() => Before::Link(fs::read_link(destination)?),
            Ok(found) if found.is_file() => {
                let saved = self.backup.path().join(self.changes.len().to_string());
                fs::copy(destination, &saved)?;
                Before::File {
                    saved,
                    mode: found.permissions().mode() & 0o7777,
                }
            }
            _ => Before::Nothing,
        };
        // All or nothing: a failed write leaves nothing to put back.
        atomic_write(destination, content, mode)
            .map_err(|e| anyhow::anyhow!("Could not install {}: {e}", destination.display()))?;
        self.changes.push(Change {
            destination: destination.to_path_buf(),
            before,
        });
        Ok(())
    }

    pub fn changed(&self) -> bool {
        !self.changes.is_empty()
    }

    /// Puts every file back. `false` if one could not be.
    pub fn restore(&self, ctx: &Ctx) -> bool {
        let mut complete = true;
        for change in self.changes.iter().rev() {
            let destination = &change.destination;
            // Unless nothing was written there.
            let remove = || {
                fs::remove_file(destination).or_else(|error| match destination.symlink_metadata() {
                    Ok(_) => Err(error),
                    Err(_) => Ok(()),
                })
            };
            let result = match &change.before {
                Before::File { saved, mode } => {
                    fs::read(saved).and_then(|old| atomic_write(destination, &old, *mode))
                }
                Before::Link(target) => remove().and_then(|()| symlink(target, destination)),
                Before::Nothing => remove(),
            };
            if let Err(error) = result {
                ctx.error(&format!(
                    "Could not restore {}: {error}",
                    change.destination.display()
                ));
                complete = false;
            }
        }
        complete
    }

    /// Keeps the saved files for the user to recover from.
    #[allow(deprecated)]
    pub fn keep(self) -> PathBuf {
        self.backup.into_path()
    }
}
