//! Checks on where a downloaded file may be written.
//!
//! The webview picks the destination, normally through the native save or
//! folder dialog, but the commands that write the file are reachable from any
//! script running in the page. A "save all" also joins a file name chosen by
//! whoever shared the file onto the folder the user picked. So the path is
//! checked here, where the file is actually created:
//!
//! - it must be absolute and contain no `..`, so a shared name like
//!   `../../Startup/x.bat` cannot climb out of the chosen folder;
//! - it must end in a file name;
//! - it must not land in a folder the system runs files from at login, nor be
//!   a hidden file directly in the home folder (`.bashrc`, `.profile`, ...).
//!
//! The last rule is defence in depth: the first two already stop a shared
//! name, and the dialog stops everything else unless the page is compromised.

use std::path::{Component, Path, PathBuf};

/// Refuse a download destination that could escape the folder the user chose
/// or plant a file that runs at the next login.
pub(crate) fn validate_download_destination(path: &Path) -> Result<(), String> {
    validate_with_env(path, &|name| std::env::var(name).ok())
}

/// [`validate_download_destination`] with the environment passed in, so the
/// rules can be tested without touching the real one.
fn validate_with_env(path: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("download destination must be an absolute path".to_owned());
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err("download destination must not contain '..'".to_owned());
    }
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return Err("download destination must end in a file name".to_owned());
    };
    if file_name.trim().is_empty() {
        return Err("download destination must end in a file name".to_owned());
    }

    if autostart_dirs(env).iter().any(|dir| is_inside(path, dir)) {
        return Err("download destination is a folder that runs files at login".to_owned());
    }

    let home = env("HOME").or_else(|| env("USERPROFILE"));
    if let (Some(home), Some(parent)) = (home, path.parent()) {
        if file_name.starts_with('.') && same_path(parent, Path::new(&home)) {
            return Err("download destination is a hidden file in the home folder".to_owned());
        }
    }
    Ok(())
}

/// Folders whose contents the system starts at login, on every desktop
/// platform the client ships for. A variable that is not set simply drops its
/// entry, so the list is right wherever it runs.
fn autostart_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let windows_startup = ["Microsoft", "Windows", "Start Menu", "Programs", "Startup"];
    for base in ["APPDATA", "PROGRAMDATA"] {
        if let Some(root) = env(base) {
            dirs.push(
                windows_startup
                    .iter()
                    .fold(PathBuf::from(root), |acc, part| acc.join(part)),
            );
        }
    }
    let home = env("HOME");
    match env("XDG_CONFIG_HOME") {
        Some(config) => dirs.push(PathBuf::from(config).join("autostart")),
        None => {
            if let Some(home) = &home {
                dirs.push(PathBuf::from(home).join(".config").join("autostart"));
            }
        }
    }
    dirs.push(PathBuf::from("/etc/xdg/autostart"));
    if let Some(home) = &home {
        dirs.push(PathBuf::from(home).join("Library").join("LaunchAgents"));
    }
    dirs
}

/// Whether `path` is `dir` or below it. Windows paths compare without regard
/// to case, as the file system does.
fn is_inside(path: &Path, dir: &Path) -> bool {
    let path = comparable(path);
    let dir = comparable(dir);
    path.len() >= dir.len() && path.iter().zip(&dir).all(|(a, b)| a == b)
}

/// Whether two paths name the same folder, under the same case rule.
fn same_path(a: &Path, b: &Path) -> bool {
    comparable(a) == comparable(b)
}

/// The path's normal components, lower-cased on Windows.
fn comparable(path: &Path) -> Vec<String> {
    path.components()
        .filter(|component| !matches!(component, Component::CurDir))
        .map(|component| {
            let text = component.as_os_str().to_string_lossy();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text.into_owned()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(name: &str) -> Option<String> {
        match name {
            "HOME" => Some("/home/patou".to_owned()),
            _ => None,
        }
    }

    fn check(path: &str) -> Result<(), String> {
        validate_with_env(Path::new(path), &env)
    }

    #[test]
    fn a_file_in_a_normal_folder_is_accepted() {
        assert!(check("/home/patou/Téléchargements/photo.png").is_ok());
        assert!(check("/home/patou/Documents/notes.txt").is_ok());
    }

    #[test]
    fn a_shared_name_cannot_climb_out_of_the_chosen_folder() {
        assert!(check("/home/patou/Téléchargements/../.config/autostart/x.desktop").is_err());
        assert!(check("/home/patou/Téléchargements/../../../etc/passwd").is_err());
    }

    #[test]
    fn a_relative_path_is_refused() {
        assert!(check("photo.png").is_err());
        assert!(check("Téléchargements/photo.png").is_err());
    }

    #[test]
    fn a_folder_without_a_file_name_is_refused() {
        assert!(check("/").is_err());
    }

    #[test]
    fn login_folders_are_refused() {
        assert!(check("/home/patou/.config/autostart/x.desktop").is_err());
        assert!(check("/etc/xdg/autostart/x.desktop").is_err());
        assert!(check("/home/patou/Library/LaunchAgents/x.plist").is_err());
    }

    #[test]
    fn hidden_files_directly_in_home_are_refused() {
        assert!(check("/home/patou/.bashrc").is_err());
        assert!(check("/home/patou/.profile").is_err());
        // A hidden file deeper down is an ordinary download.
        assert!(check("/home/patou/Documents/.notes").is_ok());
    }

    #[test]
    fn xdg_config_home_moves_the_autostart_folder() {
        let custom = |name: &str| match name {
            "HOME" => Some("/home/patou".to_owned()),
            "XDG_CONFIG_HOME" => Some("/home/patou/conf".to_owned()),
            _ => None,
        };
        assert!(
            validate_with_env(Path::new("/home/patou/conf/autostart/x.desktop"), &custom).is_err()
        );
    }

    #[test]
    fn windows_startup_folder_is_refused() {
        let windows = |name: &str| match name {
            "APPDATA" => Some("/c/Users/patou/AppData/Roaming".to_owned()),
            _ => None,
        };
        let startup =
            "/c/Users/patou/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Startup/x.bat";
        assert!(validate_with_env(Path::new(startup), &windows).is_err());
    }

    #[test]
    fn is_inside_compares_whole_components() {
        assert!(is_inside(Path::new("/a/b/c"), Path::new("/a/b")));
        assert!(!is_inside(Path::new("/a/bc/d"), Path::new("/a/b")));
    }
}
