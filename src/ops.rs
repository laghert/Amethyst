//! Rozmowa z `lpm`, który robi całą pracę. Amethyst tylko pyta i pokazuje (lpm/docs/PROTOKOL.md).

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Deb,
    Rpm,
    Aur,
    Arch,
    AppImage,
    Windows,
    Flatpak,
}

impl Kind {
    pub fn from_path(path: &str) -> Option<Kind> {
        let lower = path.to_lowercase();
        if lower.ends_with(".pkg.tar.zst") || lower.ends_with(".pkg.tar.xz") {
            return Some(Kind::Arch);
        }
        Some(match lower.rsplit_once('.')?.1 {
            "deb" => Kind::Deb,
            "rpm" => Kind::Rpm,
            "appimage" => Kind::AppImage,
            "exe" | "msi" => Kind::Windows,
            "flatpakref" => Kind::Flatpak,
            _ => return None,
        })
    }

    /// Pole `kind` z `lpm list --json`.
    fn parse(name: &str) -> Option<Kind> {
        Some(match name {
            "deb" => Kind::Deb,
            "rpm" => Kind::Rpm,
            "aur" => Kind::Aur,
            "arch" => Kind::Arch,
            "appimage" => Kind::AppImage,
            "windows" => Kind::Windows,
            "flatpak" => Kind::Flatpak,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Deb => "Pakiet Debiana i Ubuntu",
            Kind::Rpm => "Pakiet Fedory",
            Kind::Aur => "AUR",
            Kind::Arch => "Pakiet Archa",
            Kind::AppImage => "AppImage",
            Kind::Windows => "Program Windows",
            Kind::Flatpak => "Flatpak",
        }
    }
}

/// `lpm` z `PATH`, a gdy sesja go tam nie ma, z katalogu domowego.
pub fn lpm() -> String {
    let in_path = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("lpm").is_file()));
    if !in_path && let Some(home) = std::env::var_os("HOME") {
        for dir in [".cargo/bin", ".local/bin"] {
            let path = Path::new(&home).join(dir).join("lpm");
            if path.is_file() {
                return path.display().to_string();
            }
        }
    }
    "lpm".into()
}

fn argv(words: &[&str]) -> Vec<String> {
    let mut all = vec![lpm()];
    all.extend(words.iter().map(|w| w.to_string()));
    // zgodę daje okno, a o hasło pyta okienko systemowe
    all.extend(["--gui".into(), "--json".into()]);
    all
}

pub fn install(kind: Kind, source: &str) -> Vec<String> {
    match kind {
        Kind::Aur => argv(&["aur", source]),
        _ => argv(&["install", source]),
    }
}

pub fn remove(record: &Record) -> Vec<String> {
    // Flatpak spoza rejestru `lpm` zna tylko po identyfikatorze aplikacji.
    if record.kind == Kind::Flatpak {
        argv(&["remove", &record.package, "--from", "flatpak"])
    } else {
        argv(&["remove", &record.id])
    }
}

pub fn update() -> Vec<String> {
    argv(&["update", "--containers"])
}

fn query(args: &[&str]) -> Result<Value, String> {
    let out = Command::new(lpm())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "Nie znaleziono programu lpm".to_string(),
            _ => e.to_string(),
        })?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr);
        let line = text.lines().last().unwrap_or("lpm zakończył się błędem");
        return Err(line.trim_start_matches("lpm: ").to_string());
    }
    serde_json::from_slice(&out.stdout).map_err(|_| "lpm odpowiedział w nieznanym formacie".into())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub package: String,
    /// Wpis w menu programów.
    pub desktop: Option<String>,
    /// Polecenia w terminalu, gdy program nie ma wpisu w menu.
    pub commands: String,
}

fn parse_list(value: &Value) -> Vec<Record> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    value["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            // pakiety systemowe i snapy to nie sprawa tego okna
            let kind = Kind::parse(p["kind"].as_str()?)?;
            Some(Record {
                id: text(&p["registry_id"]),
                name: text(&p["name"]),
                kind,
                package: text(&p["id"]),
                desktop: p["desktop"].as_str().map(str::to_string),
                commands: text(&p["commands"]),
            })
        })
        .collect()
}

pub fn list() -> Result<Vec<Record>, String> {
    query(&["list", "--json"]).map(|v| parse_list(&v))
}

/// Co pokazać przed instalacją pliku.
#[derive(Debug, Default)]
pub struct Plan {
    pub description: Option<String>,
    pub warning: Option<String>,
    /// Ikona wyjęta z pliku przez `lpm`.
    pub icon: Option<String>,
    /// Starsza/inna wersja, którą ta instalacja zastąpi.
    pub replaces: Option<String>,
}

/// Tryb instalacji wykryty na podstawie wersji z pliku i już zainstalowanej.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallMode {
    Fresh,
    Update { old: String, new: String },
    Downgrade { old: String, new: String },
    Same(String),
}

/// Wyciąga pierwszą sekwencję wersji (np. `1.2.10`) z nazwy pliku lub ciągu znaków.
pub fn extract_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut dots = 0;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                if bytes[i] == b'.' {
                    dots += 1;
                }
                i += 1;
            }
            let s = &text[start..i];
            let s = s.trim_end_matches('.');
            if dots >= 1 && s.chars().any(|c| c.is_ascii_digit()) {
                return Some(s.to_string());
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Porównuje wersje numerycznie po segmentach rozdzielonych kropką (`1.2.10 > 1.2.9`).
pub fn cmp_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |s: &str| -> Vec<u64> {
        s.split('.')
            .map(|p| p.trim_start_matches('v').parse::<u64>().unwrap_or(0))
            .collect()
    };
    let (pa, pb) = (parts(a), parts(b));
    let len = pa.len().max(pb.len());
    for i in 0..len {
        let va = pa.get(i).copied().unwrap_or(0);
        let vb = pb.get(i).copied().unwrap_or(0);
        match va.cmp(&vb) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    a.cmp(b)
}

/// Określa, czy plik jest nową instalacją, aktualizacją, downgrade'em czy tą samą wersją.
pub fn classify_install(source_path: &str, replaces: Option<&str>) -> InstallMode {
    let Some(old_raw) = replaces.filter(|s| !s.trim().is_empty()) else {
        // Sprawdź, czy dokładnie ten sam plik jest już w rejestrze zainstalowanych.
        let file_name = Path::new(source_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_lowercase();
        if !file_name.is_empty() {
            if let Ok(existing) = list() {
                if existing.iter().any(|r| r.package.to_lowercase() == file_name || r.name.to_lowercase() == file_name) {
                    let ver = extract_version(&file_name).unwrap_or_else(|| "ta sama".into());
                    return InstallMode::Same(ver);
                }
            }
        }
        return InstallMode::Fresh;
    };

    let old_ver = extract_version(old_raw).unwrap_or_else(|| old_raw.to_string());
    let new_ver = Path::new(source_path)
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(extract_version);

    match new_ver {
        Some(new_v) => match cmp_versions(&new_v, &old_ver) {
            std::cmp::Ordering::Greater => InstallMode::Update { old: old_ver, new: new_v },
            std::cmp::Ordering::Less => InstallMode::Downgrade { old: old_ver, new: new_v },
            std::cmp::Ordering::Equal => InstallMode::Same(new_v),
        },
        None => {
            if old_raw.eq_ignore_ascii_case(Path::new(source_path).file_name().and_then(|s| s.to_str()).unwrap_or_default()) {
                InstallMode::Same(old_ver)
            } else {
                InstallMode::Update { old: old_ver, new: "nowa".into() }
            }
        }
    }
}

/// Zwraca argumenty `lpm` dla instalacji obok (`--as <nazwa>-<wersja>`).
pub fn install_alongside(kind: Kind, path: &str, suffix: &str) -> Vec<String> {
    let mut args = install(kind, path);
    let base = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("app");
    let alias = format!("{base}-{suffix}");
    args.push("--as".into());
    args.push(alias);
    args
}

pub fn plan(path: &str) -> Result<Plan, String> {
    let value = query(&["plan", "install", path])?;
    let text = |key: &str| value[key].as_str().map(str::to_string);
    Ok(Plan {
        description: text("description"),
        warning: text("warning"),
        icon: text("icon"),
        replaces: text("replaces"),
    })
}

/// Zdarzenie z wyjścia `--json`.
#[derive(Debug, PartialEq)]
pub enum Message {
    Step { title: String, index: u64, total: u64 },
    Log(String),
    Done { id: String, name: String, kept: bool },
    Failed(String),
}

pub fn message(line: &str) -> Message {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Message::Log(line.to_string());
    };
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
    match v["event"].as_str() {
        Some("step") => Message::Step {
            title: text("title"),
            index: v["index"].as_u64().unwrap_or(1),
            total: v["total"].as_u64().unwrap_or(1),
        },
        Some("done") => Message::Done {
            id: text("id"),
            name: text("name"),
            kept: v["kept"].as_bool().unwrap_or(false),
        },
        Some("error") => Message::Failed(text("message")),
        Some("warning") => Message::Log(text("message")),
        _ => Message::Log(text("line")),
    }
}

/// Program z menu o tym identyfikatorze: z rejestru `lpm` albo dowolny Flatpak.
pub fn installed(desktop_id: &str) -> Option<Record> {
    if let Some(found) = list()
        .ok()?
        .into_iter()
        .find(|r| r.desktop.as_deref() == Some(desktop_id))
    {
        return Some(found);
    }
    flatpak_entry(&exports(), desktop_id)
}

fn exports() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.map(|h| h.join(".local/share/flatpak"))
        .into_iter()
        .chain([PathBuf::from("/var/lib/flatpak")])
        .map(|d| d.join("exports/share/applications"))
        .collect()
}

fn flatpak_entry(dirs: &[PathBuf], desktop_id: &str) -> Option<Record> {
    if desktop_id.contains('/') {
        return None;
    }
    let text = dirs
        .iter()
        .find_map(|d| std::fs::read_to_string(d.join(desktop_id)).ok())?;
    let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
    let id = value("X-Flatpak=")?;
    if id.starts_with('-') || !id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
        return None;
    }
    Some(Record {
        id: id.into(),
        name: value("Name=").unwrap_or(id).to_string(),
        kind: Kind::Flatpak,
        package: id.into(),
        desktop: Some(desktop_id.into()),
        commands: String::new(),
    })
}

pub fn valid_aur_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "@._+-".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_and_skips_system_packages() {
        let value = serde_json::json!({"packages": [
            {"registry_id": "deb-a", "name": "a", "kind": "deb", "id": "a",
             "desktop": "amethyst-deb-a.desktop", "commands": ""},
            {"registry_id": "system-b", "name": "b", "kind": "system", "id": "b"},
        ]});
        let list = parse_list(&value);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].desktop.as_deref(), Some("amethyst-deb-a.desktop"));
        assert_eq!(remove(&list[0])[1..], ["remove", "deb-a", "--gui", "--json"]);
    }

    #[test]
    fn reads_events_and_plain_lines() {
        assert_eq!(
            message(r#"{"event":"done","id":"x","name":"X","kept":true}"#),
            Message::Done { id: "x".into(), name: "X".into(), kept: true }
        );
        assert_eq!(message("zwykły wiersz"), Message::Log("zwykły wiersz".into()));
        assert_eq!(
            message(r#"{"event":"error","message":"źle"}"#),
            Message::Failed("źle".into())
        );
    }

    #[test]
    fn menu_entry_resolves_to_a_flatpak() {
        let dir = std::env::temp_dir().join(format!("amethyst-menu-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("o.A.desktop"), "Name=A\nX-Flatpak=o.A\n").unwrap();
        let found = flatpak_entry(std::slice::from_ref(&dir), "o.A.desktop").unwrap();
        assert_eq!(remove(&found)[1..5], ["remove", "o.A", "--from", "flatpak"]);
        assert!(flatpak_entry(std::slice::from_ref(&dir), "../o.A.desktop").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn file_kinds_and_aur_names() {
        assert_eq!(Kind::from_path("a.PKG.TAR.ZST"), Some(Kind::Arch));
        assert_eq!(Kind::from_path("a.tar.gz"), None);
        assert!(valid_aur_name("paru-bin") && !valid_aur_name("-S"));
    }
}
