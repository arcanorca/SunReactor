//! Where the per-user installation lives.

use std::path::{Path, PathBuf};

use super::sys::Ctx;

pub(super) const PLASMA_ID: &str = "org.sunreactor.plasma";

pub(super) struct Layout {
    pub home: PathBuf,
    pub bin: PathBuf,
    pub config_home: PathBuf,
    pub state_home: PathBuf,
    pub cache_home: PathBuf,
    pub data_home: PathBuf,
}

impl Layout {
    pub fn new(ctx: &Ctx) -> anyhow::Result<Self> {
        let Some(home) = ctx.var("HOME") else {
            anyhow::bail!("HOME must be set for a user-local installation.");
        };
        let home = PathBuf::from(home);
        let xdg = |name: &str, fallback: &str| {
            ctx.var(name)
                .map_or_else(|| home.join(fallback), PathBuf::from)
        };
        Ok(Self {
            bin: home.join(".local/bin"),
            config_home: xdg("XDG_CONFIG_HOME", ".config"),
            state_home: xdg("XDG_STATE_HOME", ".local/state"),
            cache_home: xdg("XDG_CACHE_HOME", ".cache"),
            data_home: xdg("XDG_DATA_HOME", ".local/share"),
            home,
        })
    }

    /// Paths that end up in unit files and shell scripts.
    pub fn validate(&self) -> anyhow::Result<()> {
        for (name, path) in [
            ("CONFIG_HOME", &self.config_home),
            ("STATE_HOME", &self.state_home),
            ("CACHE_HOME", &self.cache_home),
        ] {
            let text = path.to_string_lossy();
            anyhow::ensure!(
                path.is_absolute(),
                "{name} must be an absolute path: {text}"
            );
            anyhow::ensure!(
                !text.contains(['\n', '\r']),
                "{name} must not contain newlines"
            );
            anyhow::ensure!(!text.contains('"'), "{name} must not contain double quotes");
        }
        Ok(())
    }

    pub fn systemd_dir(&self) -> PathBuf {
        self.config_home.join("systemd/user")
    }
    pub fn autostart_file(&self) -> PathBuf {
        self.config_home.join("autostart/sunreactord.desktop")
    }
    pub fn config_dir(&self) -> PathBuf {
        self.config_home.join("sunreactor")
    }
    pub fn state_dir(&self) -> PathBuf {
        self.state_home.join("sunreactor")
    }
    pub fn cache_dir(&self) -> PathBuf {
        self.cache_home.join("sunreactor")
    }
    pub fn plasma_prefix(&self) -> PathBuf {
        self.home.join(".local")
    }
    pub fn plasma_package(&self) -> PathBuf {
        self.data_home.join("plasma/plasmoids").join(PLASMA_ID)
    }
    pub fn backup_root(&self) -> PathBuf {
        self.data_home.join("sunreactor-backups")
    }
    pub fn qmlcache(&self) -> PathBuf {
        self.cache_home.join("plasmashell/qmlcache")
    }
}

/// `path` below `base`, as `DESTDIR` staging prefixes it.
pub(super) fn under(base: &Path, path: &Path) -> PathBuf {
    base.join(path.strip_prefix("/").unwrap_or(path))
}
