# Amethyst

Okno instalowania programów z pliku (AppImage, deb, rpm, exe, msi, flatpakref, AUR). Całą pracę robi `lpm`.

To część **CrystalOS**. Jak system się składa, aktualizuje i publikuje: `../CrystalOS/docs/SYSTEM.md`
(repo laghert/CrystalOS).

## Zasady

- Z właścicielem po polsku; teksty w programie po polsku.
- Nic nie wypychaj ani nie publikuj bez zgody. Nie buduj na GitHubie (`[skip ci]` w commicie).
- Komputer właściciela to nie CrystalOS: niczego na nim nie instaluj ani nie aktualizuj.
- Do systemu trafia commit wpisany w `CrystalOS/images/sources.lock`.

## Wygląd

Przed zmianą interfejsu przeczytaj `../CrystalOS/docs/design/calcite/STYL.md`. Biblioteka Calcite
(`CrystalDE/crates/calcite`), bez libadwaity.

## Kod

- `src/gui.rs`: ekrany (start, przeciąganie do Aplikacji, postęp, gotowe, lista).
- `src/ops.rs`: rozmowa z `lpm` (`lpm/docs/PROTOKOL.md`).
- `src/dock.rs`: przypinanie do docka. `src/task.rs`: polecenia w tle.

## Sprawdzanie

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```
