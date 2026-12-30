//! Uruchamianie poleceń w tle.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

pub enum Event {
    Line(String),
    Exit(bool),
}

/// Uchwyt pozwalający przerwać działające polecenie.
#[derive(Clone, Default)]
pub struct Cancel(Arc<Mutex<Option<u32>>>);

impl Cancel {
    pub fn cancel(&self) {
        if let Some(pid) = self.0.lock().expect("mutex").take() {
            // Cała grupa procesów, żeby nie zostały osierocone dzieci (podman, flatpak).
            let _ = Command::new("kill").args(["-TERM", "--", &format!("-{pid}")]).status();
        }
    }
}

/// Uruchamia polecenie bez powłoki; stdout i stderr wracają linia po linii.
pub fn spawn(argv: &[String], stdin: Option<String>, cancel: &Cancel) -> async_channel::Receiver<Event> {
    let (tx, rx) = async_channel::unbounded();
    let argv = argv.to_vec();
    let cancel = cancel.clone();
    std::thread::spawn(move || {
        let ok = match child(&argv, stdin.is_some()) {
            Err(e) => {
                let _ = tx.send_blocking(Event::Line(format!("{}: {e}", argv[0])));
                false
            }
            Ok(mut c) => {
                *cancel.0.lock().expect("mutex") = Some(c.id());
                if let (Some(data), Some(mut pipe)) = (stdin, c.stdin.take()) {
                    let _ = pipe.write_all(data.as_bytes());
                }
                let err = c.stderr.take().expect("piped");
                let tx2 = tx.clone();
                let t = std::thread::spawn(move || {
                    for l in BufReader::new(err).lines().map_while(Result::ok) {
                        let _ = tx2.send_blocking(Event::Line(l));
                    }
                });
                for l in BufReader::new(c.stdout.take().expect("piped")).lines().map_while(Result::ok) {
                    let _ = tx.send_blocking(Event::Line(l));
                }
                let status = c.wait();
                let _ = t.join();
                cancel.0.lock().expect("mutex").take();
                status.is_ok_and(|s| s.success())
            }
        };
        let _ = tx.send_blocking(Event::Exit(ok));
    });
    rx
}

fn child(argv: &[String], stdin: bool) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;
    Command::new(&argv[0])
        .args(&argv[1..])
        .process_group(0)
        .stdin(if stdin { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

