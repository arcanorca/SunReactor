//! Install files with rollback. Another platform gives this its own body.

use std::fs;
use std::io;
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
    /// The file that was there, saved; `None` when there was none.
    saved: Option<PathBuf>,
    mode: u32,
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
        let saved = if destination.is_file() {
            let saved = self.backup.path().join(self.changes.len().to_string());
            fs::copy(destination, &saved)?;
            Some(saved)
        } else {
            None
        };
        self.changes.push(Change {
            destination: destination.to_path_buf(),
            saved,
            mode,
        });
        atomic_write(destination, content, mode)
            .map_err(|e| anyhow::anyhow!("Could not install {}: {e}", destination.display()))
    }

    pub fn changed(&self) -> bool {
        !self.changes.is_empty()
    }

    /// Puts every file back. `false` if one could not be.
    pub fn restore(&self, ctx: &Ctx) -> bool {
        let mut complete = true;
        for change in self.changes.iter().rev() {
            let result = match &change.saved {
                Some(saved) => fs::read(saved)
                    .and_then(|old| atomic_write(&change.destination, &old, change.mode)),
                None => match fs::remove_file(&change.destination) {
                    // Nothing was written, or nothing could be there.
                    Err(e) if change.destination.symlink_metadata().is_err() => {
                        let _ = e;
                        Ok(())
                    }
                    other => other,
                },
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
