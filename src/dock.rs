//! Przypinanie do docka CrystalDE: dopisanie wpisu w `[dock] pinned` bez ruszania reszty pliku
//! i natychmiastowe wysłanie sygnału `reload` do `crystalde.sock`.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use toml_edit::{Array, DocumentMut, Item, Value};

pub fn config() -> PathBuf {
    gtk::glib::user_config_dir().join("crystalde/config.toml")
}

/// Nowa treść pliku; `None`, gdy program już jest na docku albo plik jest niepoprawny.
fn pinned(text: &str, id: &str) -> Option<String> {
    let mut doc: DocumentMut = text.parse().ok()?;
    let dock = doc.get_mut("dock")?.as_table_mut()?;
    let list = match dock.get_mut("pinned") {
        Some(Item::Value(Value::Array(arr))) => arr,
        None => {
            dock.insert("pinned", Item::Value(Value::Array(Array::new())));
            dock.get_mut("pinned")?.as_array_mut()?
        }
        _ => return None,
    };
    if list.iter().any(|v| v.as_str() == Some(id)) {
        return None;
    }
    list.push(id);
    Some(doc.to_string())
}

pub fn can_pin(config: &Path, id: &str) -> bool {
    std::fs::read_to_string(config).is_ok_and(|t| pinned(&t, id).is_some())
}

/// Wysyła `reload` do aktywnej sesji CrystalDE (najlepszy wysiłek: ignoruje brak socketu).
fn notify_reload() {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
    let sock = PathBuf::from(runtime).join("crystalde.sock");
    if let Ok(mut stream) = UnixStream::connect(sock) {
        let _ = stream.write_all(b"reload\n");
    }
}

pub fn pin(config: &Path, id: &str) -> std::io::Result<()> {
    // Dowiązanie zostaje dowiązaniem.
    let target = config.canonicalize()?;
    let Some(text) = pinned(&std::fs::read_to_string(&target)?, id) else {
        return Ok(());
    };
    let part = target.with_extension("toml.part");
    std::fs::write(&part, text)?;
    std::fs::rename(part, target)?;
    notify_reload();
    Ok(())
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

    #[test]
    fn creates_pinned_array_when_missing_under_dock() {
        let text = "[dock]\nicon_size = 48\n";
        let new = pinned(text, "app.desktop").unwrap();
        assert!(new.contains("pinned = [\"app.desktop\"]"));
    }
}
