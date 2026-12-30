# Amethyst

Okno do instalowania i usuwania programów. Całą pracę wykonuje [`lpm`](../lpm): jeden silnik, jeden rejestr. Instaluje i usuwa programy z innych dystrybucji i Windows na systemie atomic (CrystalOS), bez zmian w samym systemie.

Plik instaluje się przeciągnięciem ikony do „Aplikacji” albo przyciskiem. Uruchomiony sam, Amethyst czeka na plik i pokazuje listę programów zainstalowanych z plików, z odinstalowaniem.

| Plik | Gdzie działa |
|---|---|
| `.deb` | kontener Debiana (`amethyst-deb`) |
| `.rpm` | kontener Fedory (`amethyst-rpm`) |
| `.pkg.tar.zst`, AUR | kontener Archa (`amethyst-arch`) |
| `.AppImage` | bezpośrednio, z ikoną w menu |
| `.exe`, `.msi` | Bottles (Wine) |
| `.flatpakref` | Flatpak |

Programy bez ikony w menu dostają polecenie w `~/.local/bin`. Kontenery powstają przy pierwszym użyciu. Lista programów należy do `lpm` (stary rejestr Amethystem przenosi się sam). Polecenia terminalowe `amethyst …` trafiają do `lpm`.

```bash
cargo test
cargo run                     # okno
cargo run -- install plik.deb # terminal; pełna lista: --help
```

Wymaga: `lpm`, `podman`, `distrobox`, `flatpak`, `bsdtar`, `rpm`.

Ograniczenia: kontener nie jest piaskownicą (program widzi katalog domowy); sterowniki, moduły jądra i usługi systemowe nie zadziałają; wiele gier z anti-cheatem odmawia startu w Wine.
