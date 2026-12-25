//! Co zrobić z danym plikiem: rodzaje, kontenery, polecenia i rejestr instalacji.
//! Bez GTK, żeby dało się to testować.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Deb,
    Rpm,
    Aur,
    AppImage,
    Windows,
    /// Gotowa paczka Archa (`.pkg.tar.zst`).
    Arch,
    /// Odnośnik `.flatpakref`.
    Flatpak,
}

impl Kind {
    pub fn from_path(path: &str) -> Option<Kind> {
        let lower = path.to_lowercase();
        if lower.ends_with(".pkg.tar.zst") || lower.ends_with(".pkg.tar.xz") {
            return Some(Kind::Arch);
        }
        let ext = lower.rsplit_once('.')?.1;
        Some(match ext {
            "deb" => Kind::Deb,
            "rpm" => Kind::Rpm,
            "appimage" => Kind::AppImage,
            "exe" | "msi" => Kind::Windows,
            "flatpakref" => Kind::Flatpak,
            _ => return None,
        })
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "deb" => Kind::Deb,
            "rpm" => Kind::Rpm,
            "aur" => Kind::Aur,
            "appimage" => Kind::AppImage,
            "windows" => Kind::Windows,
            _ => return None,
        })
    }

    /// Nazwa dla człowieka.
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

    pub fn container(self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::Deb => Some(("amethyst-deb", "quay.io/toolbx-images/debian-toolbox:13")),
            Kind::Rpm => Some(("amethyst-rpm", "registry.fedoraproject.org/fedora-toolbox:45")),
            Kind::Aur | Kind::Arch => Some(("amethyst-arch", "quay.io/toolbx/arch-toolbox:latest")),
            _ => None,
        }
    }
}

/// Jedno polecenie (bez powłoki) z opisem dla użytkownika.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub title: String,
    pub argv: Vec<String>,
}

fn task(title: &str, argv: &[&str]) -> Task {
    Task { title: title.into(), argv: argv.iter().map(|s| s.to_string()).collect() }
}

pub const BOTTLE: &str = "Amethyst";
const BOTTLES: &str = "com.usebottles.bottles";
const FLATHUB: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

/// Przygotowanie zaplecza (kontener albo Bottles). Bezpieczne do powtarzania.
pub fn setup(kind: Kind) -> Vec<Task> {
    if let Some((name, image)) = kind.container() {
        let script = r#"podman container exists "$1" || {
  nvidia=; [ -e /dev/nvidiactl ] && nvidia=--nvidia
  distrobox create --yes --no-entry $nvidia --name "$1" --image "$2"
}"#;
        return vec![
            task("Tworzenie kontenera (pierwszy raz trwa kilka minut)", &["sh", "-c", script, "sh", name, image]),
            task("Uruchamianie kontenera", &["distrobox", "enter", "--name", name, "--", "true"]),
        ];
    }
    match kind {
        Kind::Windows => vec![
            task("Dodawanie Flathub", &["flatpak", "remote-add", "--user", "--if-not-exists", "flathub", FLATHUB]),
            task("Instalowanie Bottles", &["flatpak", "install", "--user", "--noninteractive", "--or-update", "flathub", BOTTLES]),
            task(
                "Tworzenie środowiska Windows",
                &["sh", "-c", r#"flatpak run --command=bottles-cli com.usebottles.bottles list bottles | grep -q -- "$1" || flatpak run --command=bottles-cli com.usebottles.bottles new --bottle-name "$1" --environment application"#, "sh", BOTTLE],
            ),
        ],
        _ => Vec::new(),
    }
}

// Skrypty wykonywane w kontenerze. Plik lub nazwa pakietu przychodzi jako $1, nigdy przez
// sklejanie tekstu. Linie AMETHYST_* trafiają do rejestru.
const APPIMAGE_INFO: &str = r#"dir=$(mktemp -d); cd "$dir" || exit 0
timeout 60 "$1" --appimage-extract '*.desktop' >/dev/null 2>&1
timeout 60 "$1" --appimage-extract .DirIcon >/dev/null 2>&1
if [ -L squashfs-root/.DirIcon ]; then
  timeout 60 "$1" --appimage-extract "$(readlink squashfs-root/.DirIcon)" >/dev/null 2>&1
fi
name=$(sed -n 's/^Name=//p' squashfs-root/*.desktop 2>/dev/null | head -n1)
[ -n "$name" ] && echo "AMETHYST_NAME=$name"
grep -qi '^Terminal=true' squashfs-root/*.desktop 2>/dev/null && echo "AMETHYST_TERMINAL=true"
if [ ! -s squashfs-root/.DirIcon ]; then
  icon=$(sed -n 's/^Icon=//p' squashfs-root/*.desktop 2>/dev/null | head -n1)
  for f in "$icon.svg" "$icon.png"; do
    timeout 60 "$1" --appimage-extract "$f" >/dev/null 2>&1
    [ -s "squashfs-root/$f" ] && { rm -f squashfs-root/.DirIcon; cp -L "squashfs-root/$f" squashfs-root/.DirIcon; break; }
  done
fi
if [ -s squashfs-root/.DirIcon ]; then
  mkdir -p "$(dirname "$2")" && cp -L squashfs-root/.DirIcon "$2" && echo "AMETHYST_ICON=$2"
fi
rm -rf "$dir""#;

// Program bez wpisu w menu (np. terminalowy) dostaje polecenie w ~/.local/bin. Nazwy, które ma
// już system, zostają w spokoju, bo ~/.local/bin jest w PATH przed /usr/bin.
const EXPORT: &str = r#"
found=
for f in $(LIST | grep '^/usr/share/applications/.*\.desktop$'); do
  distrobox-export --app "$f" && echo "AMETHYST_DESKTOP=$f" && found=1
done
if [ -z "$found" ]; then
  for f in $(LIST | grep -E '^/usr/(s?bin|games)/[^/]+$'); do
    [ -e "/run/host/usr/bin/${f##*/}" ] && continue
    distrobox-export --bin "$f" --export-path "$HOME/.local/bin" && echo "AMETHYST_BIN=$f"
  done
fi
echo "AMETHYST_PKG=$pkg""#;

fn install_script(kind: Kind) -> String {
    let (head, list) = match kind {
        Kind::Deb => (
            r#"set -e
pkg=$(dpkg-deb -f "$1" Package)
sudo apt-get update
sudo apt-get install -y "$1""#,
            r#"dpkg -L "$pkg""#,
        ),
        Kind::Rpm => (
            r#"set -e
pkg=$(rpm -qp --qf '%{NAME}' "$1")
sudo dnf install -y "$1""#,
            r#"rpm -ql "$pkg""#,
        ),
        Kind::Arch => (
            r#"set -e
pkg=$(pacman -Qqp "$1")
sudo pacman -Syu --noconfirm
sudo pacman -U --noconfirm "$1""#,
            r#"pacman -Qlq "$pkg""#,
        ),
        _ => (
            r#"set -e
pkg=$1
if ! command -v paru >/dev/null; then
  sudo pacman -Syu --needed --noconfirm base-devel git
  dir=$(mktemp -d)
  git clone --depth 1 https://aur.archlinux.org/paru-bin.git "$dir/paru"
  (cd "$dir/paru" && makepkg -si --noconfirm)
  rm -rf "$dir"
fi
paru -S --noconfirm -- "$pkg""#,
            r#"pacman -Qlq "$pkg""#,
        ),
    };
    format!("{head}{}", EXPORT.replace("LIST", list))
}

/// Aktualizuje wszystkie używane kontenery i programy Flatpak użytkownika.
pub fn update(reg: &Registry) -> Vec<Task> {
    let mut tasks = Vec::new();
    let mut seen = Vec::new();
    for (name, _) in reg.apps.iter().filter_map(|a| a.kind.container()) {
        if !seen.contains(&name) {
            seen.push(name);
            tasks.push(task(&format!("Aktualizowanie {name}"), &["distrobox", "upgrade", name]));
        }
    }
    tasks.push(task("Aktualizowanie programów Flatpak", &["flatpak", "update", "--user", "--noninteractive"]));
    tasks
}

/// Argumenty: nazwa pakietu, a potem wyeksportowane pliki (wpisy menu i programy).
fn remove_script(kind: Kind) -> String {
    let uninstall = match kind {
        Kind::Deb => r#"sudo apt-get remove -y "$pkg""#,
        Kind::Rpm => r#"sudo dnf remove -y "$pkg""#,
        _ => r#"sudo pacman -Rns --noconfirm -- "$pkg""#,
    };
    let unexport = r#"pkg=$1; shift
for f; do
  case $f in
    *.desktop) distrobox-export --app "$f" --delete ;;
    *) distrobox-export --bin "$f" --export-path "$HOME/.local/bin" --delete ;;
  esac
done"#;
    format!("{unexport}\n{uninstall}")
}

pub fn valid_aur_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "@._+-".contains(c))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Nazwa pakietu w kontenerze albo ścieżka AppImage/instalatora.
    pub package: String,
    #[serde(default)]
    pub desktop_files: Vec<String>,
    /// Programy z kontenera dostępne w terminalu.
    #[serde(default)]
    pub bins: Vec<String>,
}

impl Record {
    /// Polecenia, którymi uruchamia się program bez wpisu w menu.
    pub fn commands(&self) -> String {
        let names: Vec<&str> = self.bins.iter().filter_map(|b| b.rsplit('/').next()).take(4).collect();
        names.join(", ")
    }

    /// Identyfikator wpisu w menu: `distrobox-export` poprzedza nazwę nazwą kontenera.
    pub fn launcher(&self) -> Option<String> {
        if self.kind == Kind::Flatpak {
            return Some(format!("{}.desktop", self.package));
        }
        let name = Path::new(self.desktop_files.first()?).file_name()?.to_str()?;
        Some(match self.kind.container() {
            Some((container, _)) => format!("{container}-{name}"),
            None => name.to_string(),
        })
    }
}

/// Opis pakietu do pokazania przed instalacją. Niczego nie uruchamia z samego pliku.
pub fn describe(kind: Kind, path: &str) -> Option<String> {
    let run = |script: &str| {
        let out = std::process::Command::new("sh").args(["-c", script, "sh", path]).env("LC_ALL", "C.UTF-8").output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !text.is_empty()).then_some(text)
    };
    match kind {
        Kind::Rpm => run(r#"rpm -qp --nosignature --qf '%{NAME} %{VERSION}\n%{SUMMARY}' "$1" 2>/dev/null"#),
        Kind::Deb => {
            let control = run(r#"bsdtar -xOf "$1" 'control.tar*' | bsdtar -xOf - '*control'"#)?;
            let field = |f: &str| control.lines().find_map(|l| l.strip_prefix(f)).unwrap_or_default().trim().to_string();
            Some(format!("{} {}\n{}", field("Package:"), field("Version:"), field("Description:")))
        }
        Kind::Arch => run(r#"bsdtar -xOf "$1" .PKGINFO | sed -n 's/^pkgname = //p;s/^pkgver = //p;s/^pkgdesc = //p'"#).map(|t| t.replacen('\n', " ", 1)),
        _ => None,
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Registry {
    pub apps: Vec<Record>,
}

impl Registry {
    pub fn load(path: &Path) -> Result<Registry, String> {
        match std::fs::read_to_string(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
            // Uszkodzonego rejestru nie nadpisujemy po cichu.
            Ok(s) => serde_json::from_str(&s).map_err(|e| format!("uszkodzony rejestr {}: {e}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let dir = path.parent().ok_or("rejestr bez katalogu")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(|e| e.to_string())?)
            .and_then(|()| std::fs::rename(&tmp, path))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn put(&mut self, r: Record) {
        self.apps.retain(|a| a.id != r.id);
        self.apps.push(r);
    }

    pub fn take(&mut self, id: &str) -> Option<Record> {
        let i = self.apps.iter().position(|a| a.id == id)?;
        Some(self.apps.remove(i))
    }
}

pub struct Paths {
    pub home: PathBuf,
}

impl Paths {
    pub fn current() -> Paths {
        Paths { home: std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from) }
    }

    pub fn registry(&self) -> PathBuf {
        self.home.join(".local/share/amethyst/apps.json")
    }

    fn staging(&self) -> PathBuf {
        self.home.join(".cache/amethyst/staging")
    }

    fn icon(&self, appimage: &str) -> PathBuf {
        self.home.join(".local/share/amethyst/icons").join(safe_name(Path::new(appimage)))
    }

    fn applications(&self) -> PathBuf {
        self.home.join(".local/share/applications")
    }
}

/// Nazwa pliku sprowadzona do bezpiecznych znaków (trafia do `Exec=` i ścieżek).
fn safe_name(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' }).collect();
    clean.trim_start_matches(['.', '-']).to_string()
}

pub struct Install {
    pub kind: Kind,
    pub source: String,
    pub tasks: Vec<Task>,
}

/// Kopiuje plik tam, gdzie widzi go zaplecze, i układa listę poleceń.
pub fn prepare(paths: &Paths, kind: Kind, source: &str) -> Result<Install, String> {
    let mut tasks = setup(kind);
    let title = format!("Instalowanie {source}");
    if kind == Kind::Aur {
        if !valid_aur_name(source) {
            return Err(format!("Niepoprawna nazwa pakietu AUR: {source}"));
        }
        let name = kind.container().expect("aur").0;
        tasks.push(task(&title, &["distrobox", "enter", "--name", name, "--", "sh", "-c", &install_script(kind), "sh", source]));
        return Ok(Install { kind, source: source.into(), tasks });
    }
    let src = Path::new(source);
    if !src.is_file() {
        return Err(format!("Nie ma takiego pliku: {source}"));
    }
    if kind == Kind::Flatpak {
        let text = std::fs::read_to_string(src).map_err(|e| format!("{source}: {e}"))?;
        let id = text.lines().find_map(|l| l.strip_prefix("Name=")).map(str::trim).unwrap_or_default();
        if id.is_empty() || id.starts_with('-') || !id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err("To nie jest poprawny plik Flatpak.".into());
        }
        tasks.push(task(&title, &["flatpak", "install", "--user", "--noninteractive", "--or-update", "--from", source]));
        return Ok(Install { kind, source: id.into(), tasks });
    }
    let file = safe_name(src);
    let dir = match kind {
        Kind::AppImage => paths.home.join("Applications"),
        Kind::Windows => paths.home.join(".var/app/com.usebottles.bottles/data/amethyst"),
        _ => paths.staging(),
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(&file);
    if dest != src {
        std::fs::copy(src, &dest).map_err(|e| format!("kopiowanie: {e}"))?;
    }
    let dest = dest.display().to_string();
    match kind {
        Kind::Deb | Kind::Rpm | Kind::Arch => {
            let name = kind.container().expect("kontener").0;
            tasks.push(task(&title, &["distrobox", "enter", "--name", name, "--", "sh", "-c", &install_script(kind), "sh", &dest]));
        }
        Kind::Windows => tasks.push(task(
            "Uruchamianie instalatora Windows",
            &["flatpak", "run", "--command=bottles-cli", BOTTLES, "run", "-b", BOTTLE, "-e", &dest],
        )),
        Kind::AppImage => {
            tasks.push(task("Nadawanie praw do uruchamiania", &["chmod", "755", &dest]));
            // Użytkownik już się zgodził na uruchamianie tego pliku. Brak ikony nie jest błędem.
            let icon = paths.icon(&dest).display().to_string();
            tasks.push(task("Odczytywanie nazwy i ikony", &["sh", "-c", APPIMAGE_INFO, "sh", &dest, &icon]));
        }
        Kind::Aur | Kind::Flatpak => unreachable!("obsłużone wyżej"),
    }
    Ok(Install { kind, source: dest, tasks })
}

/// Zapisuje udaną instalację. `output` to linie wypisane przez polecenia.
pub fn record(paths: &Paths, done: &Install, output: &[String]) -> Result<Record, String> {
    let marker = |m: &str| output.iter().filter_map(|l| l.strip_prefix(m).map(str::to_string)).collect::<Vec<_>>();
    let file_stem = Path::new(&done.source).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| done.source.clone());
    let mut rec = Record { id: String::new(), name: file_stem.clone(), kind: done.kind, package: done.source.clone(), desktop_files: Vec::new(), bins: Vec::new() };
    match done.kind {
        Kind::Deb | Kind::Rpm | Kind::Aur | Kind::Arch => {
            rec.package = marker("AMETHYST_PKG=").pop().ok_or("instalacja nie zwróciła nazwy pakietu")?;
            rec.name = rec.package.clone();
            rec.desktop_files = marker("AMETHYST_DESKTOP=");
            rec.bins = marker("AMETHYST_BIN=");
        }
        Kind::AppImage => {
            let desktop = paths.applications().join(format!("amethyst-appimage-{file_stem}.desktop"));
            std::fs::create_dir_all(paths.applications()).map_err(|e| e.to_string())?;
            let exec = done.source.replace('\\', "\\\\").replace('"', "\\\"");
            // Nazwa pochodzi z obcego pliku: jedna linia bez znaków sterujących.
            if let Some(name) = marker("AMETHYST_NAME=").pop() {
                rec.name = name.chars().filter(|c| !c.is_control()).take(80).collect();
            }
            let icon = marker("AMETHYST_ICON=").pop().unwrap_or_else(|| "application-x-executable".into());
            let terminal = !marker("AMETHYST_TERMINAL=").is_empty();
            std::fs::write(
                &desktop,
                format!("[Desktop Entry]\nType=Application\nName={}\nExec=\"{exec}\" %U\nIcon={icon}\nTerminal={terminal}\nCategories=Utility;\n", rec.name),
            )
            .map_err(|e| e.to_string())?;
            rec.desktop_files = vec![desktop.display().to_string()];
        }
        Kind::Flatpak => {
            // org.gnome.clocks → Clocks
            let last = done.source.rsplit('.').next().unwrap_or(&done.source);
            let mut chars = last.chars();
            rec.name = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
        }
        Kind::Windows => {}
    }
    // Dla AppImage w identyfikatorze zostaje nazwa pliku, bo nazwa wyświetlana może się powtórzyć.
    let key = if done.kind == Kind::AppImage { &file_stem } else { &rec.name };
    rec.id = format!("{}-{key}", format!("{:?}", rec.kind).to_lowercase());
    let mut reg = Registry::load(&paths.registry())?;
    reg.put(rec.clone());
    reg.save(&paths.registry())?;
    Ok(rec)
}

/// Program stojący za wpisem w menu: z rejestru Amethyst albo Flatpak (także z LStore).
pub fn installed(paths: &Paths, desktop_id: &str) -> Option<Record> {
    let reg = Registry::load(&paths.registry()).ok()?;
    if let Some(rec) = reg.apps.into_iter().find(|r| r.launcher().as_deref() == Some(desktop_id)) {
        return Some(rec);
    }
    if desktop_id.contains('/') {
        return None;
    }
    let exports = [paths.home.join(".local/share/flatpak"), PathBuf::from("/var/lib/flatpak")];
    let text = exports.iter().find_map(|d| std::fs::read_to_string(d.join("exports/share/applications").join(desktop_id)).ok())?;
    let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
    let id = value("X-Flatpak=")?;
    if id.starts_with('-') || !id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
        return None;
    }
    let name = value("Name=").unwrap_or(id).to_string();
    Some(Record { id: format!("flatpak-{name}"), name, kind: Kind::Flatpak, package: id.into(), desktop_files: Vec::new(), bins: Vec::new() })
}

pub fn removal(rec: &Record) -> Vec<Task> {
    match rec.kind.container() {
        Some((name, _)) => {
            let mut argv: Vec<String> = ["distrobox", "enter", "--name", name, "--", "sh", "-c", &remove_script(rec.kind), "sh", &rec.package]
                .map(String::from)
                .to_vec();
            argv.extend(rec.desktop_files.iter().chain(&rec.bins).cloned());
            vec![Task { title: format!("Usuwanie {}", rec.name), argv }]
        }
        None if rec.kind == Kind::AppImage => {
            let mut argv = vec!["rm".to_string(), "-f".into(), "--".into(), rec.package.clone()];
            argv.extend(rec.desktop_files.iter().cloned());
            argv.push(Paths::current().icon(&rec.package).display().to_string());
            vec![Task { title: format!("Usuwanie {}", rec.name), argv }]
        }
        None if rec.kind == Kind::Flatpak => {
            vec![task(&format!("Usuwanie {}", rec.name), &["flatpak", "uninstall", "--noninteractive", &rec.package])]
        }
        // Programy Windows odinstalowuje się w samym Bottles.
        None => vec![task(
            "Otwieranie Bottles (odinstaluj program w „Programy”)",
            &["flatpak", "run", BOTTLES],
        )],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> Paths {
        let home = std::env::temp_dir().join(format!("amethyst-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        Paths { home }
    }

    #[test]
    fn kinds_and_names() {
        assert_eq!(Kind::from_path("/a/Setup.EXE"), Some(Kind::Windows));
        assert_eq!(Kind::from_path("x.AppImage"), Some(Kind::AppImage));
        assert_eq!(Kind::from_path("x.tar.gz"), None);
        assert_eq!(Kind::from_path("foo-1-1-x86_64.pkg.tar.zst"), Some(Kind::Arch));
        assert!(valid_aur_name("visual-studio-code-bin"));
        for bad in ["-S", "a;b", "a b", "$(x)", ""] {
            assert!(!valid_aur_name(bad), "{bad}");
        }
    }

    #[test]
    fn hostile_file_name_stays_an_argument() {
        let p = temp("deb");
        let src = p.home.join("$(reboot) x.deb");
        std::fs::write(&src, "x").unwrap();
        let i = prepare(&p, Kind::Deb, &src.display().to_string()).unwrap();
        let install = &i.tasks.last().unwrap().argv;
        assert!(install.last().unwrap().ends_with("/staging/--reboot--x.deb") || install.last().unwrap().ends_with("reboot--x.deb"));
        assert!(!install.iter().any(|a| a.contains("$(reboot)")));
        std::fs::remove_dir_all(p.home).unwrap();
    }

    #[test]
    fn launcher_matches_exported_entry() {
        let mut r = Record { id: "deb-a".into(), name: "a".into(), kind: Kind::Deb, package: "a".into(), desktop_files: vec!["/usr/share/applications/a.desktop".into()], bins: Vec::new() };
        assert_eq!(r.launcher().as_deref(), Some("amethyst-deb-a.desktop"));
        r.desktop_files.clear();
        assert_eq!(r.launcher(), None);
    }

    #[test]
    fn terminal_programs_are_recorded_and_removed() {
        let p = temp("bin");
        let i = Install { kind: Kind::Deb, source: "/x/a.deb".into(), tasks: Vec::new() };
        let out = ["AMETHYST_BIN=/usr/games/hello".to_string(), "AMETHYST_PKG=hello".into()];
        let rec = record(&p, &i, &out).unwrap();
        assert_eq!(rec.commands(), "hello");
        assert!(removal(&rec)[0].argv.contains(&"/usr/games/hello".to_string()));
        std::fs::remove_dir_all(p.home).unwrap();
    }

    #[test]
    fn menu_entry_resolves_to_a_flatpak() {
        let p = temp("menu");
        let dir = p.home.join(".local/share/flatpak/exports/share/applications");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("org.example.App.desktop"), "[Desktop Entry]\nName=Przykład\nX-Flatpak=org.example.App\n").unwrap();
        let rec = installed(&p, "org.example.App.desktop").unwrap();
        assert_eq!((rec.name.as_str(), rec.package.as_str()), ("Przykład", "org.example.App"));
        assert!(installed(&p, "firefox.desktop").is_none());
        std::fs::remove_dir_all(p.home).unwrap();
    }

    #[test]
    fn flatpakref_id_is_checked() {
        let p = temp("ref");
        let src = p.home.join("a.flatpakref");
        std::fs::write(&src, "[Flatpak Ref]\nName=org.example.App\n").unwrap();
        assert_eq!(prepare(&p, Kind::Flatpak, src.to_str().unwrap()).unwrap().source, "org.example.App");
        std::fs::write(&src, "[Flatpak Ref]\nName=--system x\n").unwrap();
        assert!(prepare(&p, Kind::Flatpak, src.to_str().unwrap()).is_err());
        std::fs::remove_dir_all(p.home).unwrap();
    }

    #[test]
    fn update_covers_each_container_once() {
        let rec = |id: &str, kind| Record { id: id.into(), name: id.into(), kind, package: id.into(), desktop_files: Vec::new(), bins: Vec::new() };
        let reg = Registry { apps: vec![rec("a", Kind::Deb), rec("b", Kind::Deb), rec("c", Kind::Arch), rec("d", Kind::Aur), rec("e", Kind::Windows)] };
        assert_eq!(update(&reg).len(), 3);
    }

    #[test]
    fn appimage_roundtrip() {
        let p = temp("appimage");
        let src = p.home.join("Tool.AppImage");
        std::fs::write(&src, "x").unwrap();
        let i = prepare(&p, Kind::AppImage, &src.display().to_string()).unwrap();
        let rec = record(&p, &i, &["AMETHYST_NAME=Ładne Narzędzie".into(), "AMETHYST_TERMINAL=true".into()]).unwrap();
        assert_eq!((rec.name.as_str(), rec.id.as_str()), ("Ładne Narzędzie", "appimage-Tool"));
        let entry = std::fs::read_to_string(&rec.desktop_files[0]).unwrap();
        assert!(entry.contains("Terminal=true"), "{entry}");
        let mut reg = Registry::load(&p.registry()).unwrap();
        assert_eq!(reg.apps.len(), 1);
        let rm = removal(&reg.take(&rec.id).unwrap());
        assert!(rm[0].argv.contains(&rec.package));
        std::fs::remove_dir_all(p.home).unwrap();
    }

    #[test]
    fn package_record_uses_markers_and_corrupt_registry_is_kept() {
        let p = temp("reg");
        let i = Install { kind: Kind::Deb, source: "/x/a.deb".into(), tasks: Vec::new() };
        let out = ["noise".to_string(), "AMETHYST_DESKTOP=/usr/share/applications/a.desktop".into(), "AMETHYST_PKG=alpha".into()];
        let rec = record(&p, &i, &out).unwrap();
        assert_eq!((rec.id.as_str(), rec.desktop_files.len()), ("deb-alpha", 1));
        std::fs::write(p.registry(), "{").unwrap();
        assert!(record(&p, &i, &out).is_err());
        assert_eq!(std::fs::read_to_string(p.registry()).unwrap(), "{");
        std::fs::remove_dir_all(p.home).unwrap();
    }
}
