//! Amethyst: instalacja i usuwanie .deb, .rpm, .AppImage, .exe/.msi, Flatpak oraz pakietów Archa i AUR.

mod gui;
mod ops;
mod task;
mod theme;

use ops::{Kind, Paths, Registry, Task};
use std::process::{Command, ExitCode};

const HELP: &str = "amethyst [PLIK]          okno: instalacja pliku lub lista programów
amethyst install PLIK   instalacja w terminalu
amethyst aur NAZWA      pakiet z AUR
amethyst setup RODZAJ   przygotuj deb | rpm | aur | windows
amethyst list           zainstalowane programy
amethyst update         aktualizuj programy i kontenery
amethyst remove ID      odinstaluj";

/// Uruchamia zadania w terminalu i zwraca wypisane linie.
fn run_cli(tasks: &[Task]) -> Result<Vec<String>, String> {
    use std::io::{BufRead, BufReader};
    let mut output = Vec::new();
    for t in tasks {
        println!("== {}", t.title);
        let mut child = Command::new(&t.argv[0])
            .args(&t.argv[1..])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", t.argv[0]))?;
        for line in BufReader::new(child.stdout.take().expect("piped")).lines().map_while(Result::ok) {
            println!("{line}");
            output.push(line);
        }
        if !child.wait().map_err(|e| e.to_string())?.success() {
            return Err(format!("nie powiodło się: {}", t.title));
        }
    }
    Ok(output)
}

fn install_cli(kind: Kind, source: &str) -> Result<(), String> {
    let paths = Paths::current();
    let plan = ops::prepare(&paths, kind, source)?;
    let out = run_cli(&plan.tasks)?;
    let rec = ops::record(&paths, &plan, &out)?;
    println!("Zainstalowano: {} ({})", rec.name, rec.id);
    Ok(())
}

fn cli(args: &[String]) -> Option<Result<(), String>> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match a.as_slice() {
        ["--help"] | ["-h"] => {
            println!("{HELP}");
            Ok(())
        }
        ["install", file] => Kind::from_path(file)
            .ok_or_else(|| format!("nieobsługiwany plik: {file}"))
            .and_then(|k| install_cli(k, file)),
        ["aur", name] => install_cli(Kind::Aur, name),
        ["setup", kind] => Kind::parse(kind)
            .ok_or_else(|| format!("nieznany rodzaj: {kind}"))
            .and_then(|k| run_cli(&ops::setup(k)).map(drop)),
        ["list"] => Registry::load(&Paths::current().registry()).map(|r| {
            for a in r.apps {
                println!("{}\t{}", a.id, a.name);
            }
        }),
        ["update"] => Registry::load(&Paths::current().registry()).and_then(|r| run_cli(&ops::update(&r)).map(drop)),
        ["remove", id] => remove_cli(id),
        _ => return None,
    })
}

fn remove_cli(id: &str) -> Result<(), String> {
    let path = Paths::current().registry();
    let mut reg = Registry::load(&path)?;
    let rec = reg.take(id).ok_or_else(|| format!("nie ma programu {id}"))?;
    run_cli(&ops::removal(&rec))?;
    reg.save(&path)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli(&args) {
        Some(Ok(())) => ExitCode::SUCCESS,
        Some(Err(e)) => {
            eprintln!("błąd: {e}");
            ExitCode::FAILURE
        }
        // Z docka i wyszukiwarki: okno z pytaniem o odinstalowanie.
        None => match args.as_slice() {
            [command, id] if command == "uninstall" => gui::run(gui::Open::Uninstall(id.clone())),
            _ => gui::run(args.first().cloned().map_or(gui::Open::List, gui::Open::File)),
        },
    }
}
