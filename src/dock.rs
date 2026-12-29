//! Przypinanie do docka CrystalDE: dopisanie wpisu w `[dock] pinned`, bez ruszania reszty pliku.

use std::path::{Path, PathBuf};
use toml_edit::DocumentMut;

pub fn config() -> PathBuf {
    gtk::glib::user_config_dir().join("crystalde/config.toml")
}

/// Nowa treść pliku; `None`, gdy nie ma docka albo program już na nim jest.
fn pinned(text: &str, id: &str) -> Option<String> {
    let mut doc: DocumentMut = text.parse().ok()?;
    let list = doc.get_mut("dock")?.get_mut("pinned")?.as_array_mut()?;
    if list.iter().any(|v| v.as_str() == Some(id)) {
        return None;
    }
    list.push(id);
    Some(doc.to_string())
}

pub fn can_pin(config: &Path, id: &str) -> bool {
    std::fs::read_to_string(config).is_ok_and(|t| pinned(&t, id).is_some())
}

pub fn pin(config: &Path, id: &str) -> std::io::Result<()> {
    // Dowiązanie zostaje dowiązaniem.
    let target = config.canonicalize()?;
    let Some(text) = pinned(&std::fs::read_to_string(&target)?, id) else {
        return Ok(());
    };
    let part = target.with_extension("toml.part");
    std::fs::write(&part, text)?;
    std::fs::rename(part, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_once_and_keeps_the_rest() {
        let text = "# moje\n[dock]\npinned = [\"a.desktop\"]\n[taskbar]\npinned = []\n";
        let new = pinned(text, "b.desktop").unwrap();
        assert!(new.starts_with("# moje\n"));
        assert!(new.contains("\"a.desktop\", \"b.desktop\""));
        assert!(new.ends_with("[taskbar]\npinned = []\n"));
        assert_eq!(pinned(&new, "b.desktop"), None);
        assert_eq!(pinned("[general]\n", "b.desktop"), None);
    }
}
