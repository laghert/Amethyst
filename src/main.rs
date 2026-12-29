//! Amethyst: okno do instalowania i usuwania programów. Całą pracę wykonuje `lpm`.

mod dock;
mod gui;
mod ops;
mod task;
mod theme;

use std::io::IsTerminal;
use std::process::{Command, ExitCode};

const HELP: &str = "amethyst [PLIK]          okno: instalacja pliku lub lista programów
amethyst install PLIK   instalacja w terminalu
amethyst aur NAZWA      pakiet z AUR
amethyst setup RODZAJ   przygotuj deb | rpm | arch | aur | windows
amethyst list           zainstalowane programy
amethyst update         aktualizuj programy i kontenery
amethyst remove ID      odinstaluj
Polecenia terminalowe wykonuje `lpm`.";

/// Polecenie `lpm` odpowiadające dawnemu poleceniu `amethyst`. Bez terminala pytać nie ma kogo,
/// a hasło podaje się w okienku systemowym.
fn forward(args: &[&str], terminal: bool) -> Option<Vec<String>> {
    let words: &[&str] = match args {
        ["install", file] => &["install", file],
        ["aur", name] => &["aur", name],
        ["setup", kind] => &["setup", kind],
        ["remove", id] => &["remove", id],
        ["update"] => &["update", "--containers"],
        _ => return None,
    };
    let consent = if terminal { "--no-confirm" } else { "--gui" };
    Some(words.iter().copied().chain([consent]).map(str::to_string).collect())
}

fn cli(args: &[String]) -> Option<ExitCode> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let fail = |message: String| {
        eprintln!("błąd: {message}");
        ExitCode::FAILURE
    };
    match a.as_slice() {
        ["--help" | "-h"] => println!("{HELP}"),
        ["list"] => match ops::list() {
            Ok(list) => list.iter().for_each(|r| println!("{}\t{}", r.id, r.name)),
            Err(e) => return Some(fail(e)),
        },
        _ => {
            let command = forward(&a, std::io::stdin().is_terminal())?;
            return Some(match Command::new(ops::lpm()).args(command).status() {
                Ok(s) => ExitCode::from(s.code().unwrap_or(1) as u8),
                Err(e) => fail(format!("lpm: {e}")),
            });
        }
    }
    Some(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    cli(&args).unwrap_or_else(|| match args.as_slice() {
        // Z docka i wyszukiwarki: okno z pytaniem o odinstalowanie.
        [command, id] if command == "uninstall" => gui::run(gui::Open::Uninstall(id.clone())),
        _ => gui::run(args.first().cloned().map_or(gui::Open::List, gui::Open::File)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_commands_go_to_lpm() {
        assert_eq!(
            forward(&["install", "a.deb"], false).unwrap(),
            ["install", "a.deb", "--gui"]
        );
        assert_eq!(
            forward(&["update"], true).unwrap(),
            ["update", "--containers", "--no-confirm"]
        );
        assert!(forward(&["uninstall", "x"], true).is_none());
    }
}
