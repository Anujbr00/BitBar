//! Cross-platform directories, private permissions, PATH probing, and detached spawns.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn config_base_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        return dir;
    }
    #[cfg(windows)]
    {
        if let Some(dir) = std::env::var_os("APPDATA").map(PathBuf::from) {
            return dir;
        }
        if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            return home.join("AppData").join("Roaming");
        }
    }
    #[cfg(unix)]
    {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            return home.join(".config");
        }
    }
    PathBuf::from(".")
}

pub fn data_base_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        return dir;
    }
    #[cfg(windows)]
    {
        if let Some(dir) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            return dir.join("data");
        }
        if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            return home.join("AppData").join("Local").join("data");
        }
    }
    #[cfg(unix)]
    {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            return home.join(".local").join("share");
        }
    }
    PathBuf::from(".")
}

pub fn cache_base_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from) {
        return Some(dir);
    }
    #[cfg(windows)]
    {
        if let Some(dir) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            return Some(dir.join("cache"));
        }
        return Some(std::env::temp_dir());
    }
    #[cfg(unix)]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache"))
    }
}

pub fn runtime_root_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        return Ok(dir);
    }
    #[cfg(windows)]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let root = base.join("bitchord-run");
        create_private_dir(&root)
            .map_err(|_| "could not prepare the Windows runtime directory".to_owned())?;
        return Ok(root);
    }
    #[cfg(unix)]
    {
        Err("XDG_RUNTIME_DIR is missing; start a user session with a runtime directory".to_owned())
    }
}

pub fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
    }
}

pub fn set_private_file_permissions(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

pub fn set_executable_permissions(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

pub fn configure_detached(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        command.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
    }
}

pub fn configure_no_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub fn on_path(tool: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::env::split_paths(&paths).any(|dir| {
            fs::metadata(dir.join(tool))
                .is_ok_and(|info| info.is_file() && info.mode() & 0o111 != 0)
        })
    }
    #[cfg(windows)]
    {
        let lower = tool.to_ascii_lowercase();
        let exts: &[&str] =
            if lower.ends_with(".exe") || lower.ends_with(".cmd") || lower.ends_with(".bat") {
                &[""]
            } else {
                &[".exe", ".cmd", ".bat", ""]
            };
        std::env::split_paths(&paths).any(|dir| {
            exts.iter().any(|ext| {
                let candidate = if ext.is_empty() {
                    dir.join(tool)
                } else {
                    dir.join(format!("{tool}{ext}"))
                };
                fs::metadata(candidate).is_ok_and(|info| info.is_file())
            })
        })
    }
}
