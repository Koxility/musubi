//! Starting with the computer, through an entry in the user's autostart folder. The file
//! itself is the setting, so a change made in the desktop's own settings counts as well.

use std::path::{Path, PathBuf};

use crate::{Core, Result};

/// The path as a quoted argument of an `Exec` line, see `desktop_quote` in
/// `packaging/install.sh`.
fn quote(path: &str) -> String {
    let mut quoted = String::from("\"");
    for c in path.chars() {
        match c {
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

fn entry(program: &Path) -> String {
    let program = program.to_string_lossy();
    // After an update the running program's own path carries this mark.
    let program = program.strip_suffix(" (deleted)").unwrap_or(&program);
    // Without the program, for example after uninstalling, TryExec makes desktops skip it.
    format!(
        "[Desktop Entry]\nType=Application\nName=Musubi\nIcon=musubi\nExec={} gui --hidden\n\
         TryExec={}\nTerminal=false\n",
        quote(program),
        program.replace('\\', "\\\\"),
    )
}

impl Core {
    fn autostart_file(&self) -> PathBuf {
        self.inner.paths.autostart_dir.join("musubi.desktop")
    }

    /// Whether Musubi starts with the computer.
    pub fn autostart(&self) -> bool {
        self.autostart_file().exists()
    }

    pub fn set_autostart(&self, on: bool) -> Result<()> {
        let file = self.autostart_file();
        if on == file.exists() {
            return Ok(());
        }
        if on {
            std::fs::create_dir_all(&self.inner.paths.autostart_dir)?;
            std::fs::write(&file, entry(&std::env::current_exe()?))?;
        } else {
            std::fs::remove_file(&file)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoreOptions, Paths};

    #[test]
    fn the_entry_starts_this_program_without_a_window() {
        let text = entry(Path::new("/home/me/my apps/musubi (deleted)"));
        assert!(text.contains("\nExec=\"/home/me/my apps/musubi\" gui --hidden\n"));
        assert!(text.contains("\nTryExec=/home/me/my apps/musubi\n"));
        assert_eq!(quote("/a$b%c"), "\"/a\\\\$b%%c\"");
    }

    #[tokio::test]
    async fn autostart_is_switched_by_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(Paths::under(dir.path()).unwrap(), CoreOptions::default())
            .await
            .unwrap();
        assert!(!core.autostart());
        core.set_autostart(true).unwrap();
        core.set_autostart(true).unwrap();
        assert!(core.autostart());
        core.set_autostart(false).unwrap();
        core.set_autostart(false).unwrap();
        assert!(!core.autostart());
    }
}
