//! Okno Amethyst: lista programów, potwierdzenie instalacji i postęp.

use crate::ops::{self, Kind, Paths, Record, Registry, Task};
use crate::task::{Cancel, Event, TaskView, spawn};
use crate::theme;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::process::ExitCode;
use std::rc::Rc;

const APP_ID: &str = "dev.crystalde.Amethyst";

struct Win {
    window: adw::ApplicationWindow,
    view: adw::ToolbarView,
    back: gtk::Button,
    /// Trwające polecenie; zamknięcie okna je przerywa.
    cancel: std::cell::RefCell<Cancel>,
    busy: std::cell::Cell<bool>,
}

pub enum Open {
    List,
    File(String),
    /// Identyfikator wpisu z menu programów.
    Uninstall(String),
}

pub fn run(open: Open) -> ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_startup(|_| theme::install());
    app.connect_activate(move |app| {
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        let back = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text("Wróć do listy").visible(false).build();
        header.pack_start(&back);
        view.add_top_bar(&header);
        let window = adw::ApplicationWindow::builder().application(app).title("Amethyst").default_width(680).default_height(640).width_request(360).height_request(320).content(&view).build();
        let win = Rc::new(Win { window, view, back, cancel: Default::default(), busy: Default::default() });
        let w = win.clone();
        win.back.connect_clicked(move |_| home(&w));
        let w = win.clone();
        win.window.connect_close_request(move |_| {
            if !w.busy.get() {
                return glib::Propagation::Proceed;
            }
            let dialog = adw::AlertDialog::new(Some("Przerwać instalację?"), Some("Trwa praca. Zamknięcie okna ją przerwie."));
            dialog.add_responses(&[("no", "Zostaw"), ("yes", "Przerwij i zamknij")]);
            dialog.set_response_appearance("yes", adw::ResponseAppearance::Destructive);
            let win = w.clone();
            dialog.connect_response(Some("yes"), move |_, _| {
                win.busy.set(false);
                win.cancel.borrow().cancel();
                win.window.close();
            });
            dialog.present(Some(&w.window));
            glib::Propagation::Stop
        });
        match &open {
            Open::File(f) => confirm(&win, f),
            _ => home(&win),
        }
        win.window.present();
        if let Open::Uninstall(id) = &open {
            match ops::installed(&Paths::current(), id) {
                Some(rec) => ask_remove(&win, rec),
                None => message(&win, "dialog-information-symbolic", "Nie można odinstalować", "Ten program nie został zainstalowany przez Amethyst ani Flatpak."),
            }
        }
    });
    if app.run_with_args::<String>(&[]) == glib::ExitCode::SUCCESS { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn page(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder().maximum_size(640).child(content).margin_top(12).margin_bottom(28).margin_start(20).margin_end(20).build();
    gtk::ScrolledWindow::builder().child(&clamp).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build()
}

fn message(win: &Win, icon: &str, title: &str, text: &str) {
    win.back.set_visible(true);
    win.view.set_content(Some(&adw::StatusPage::builder().icon_name(icon).title(title).description(theme::escape(text)).build()));
}

fn warning(kind: Kind) -> &'static str {
    match kind {
        Kind::Aur => "Pakiety AUR tworzą użytkownicy i nikt ich nie weryfikuje.",
        Kind::Windows => "Program uruchomi się przez Wine w Bottles. Nie każdy zadziała, a gry z ochroną anti-cheat często odmawiają startu.",
        Kind::Flatpak => "Program ma dostęp tylko do tego, na co pozwala jego paczka.",
        Kind::AppImage => "Program dostanie dostęp do Twoich plików. Instaluj tylko z zaufanych źródeł.",
        _ => "Program działa w kontenerze, ale widzi Twoje pliki. Instaluj tylko z zaufanych źródeł. Sterowniki i usługi systemowe tak nie zadziałają.",
    }
}

fn first_use(kind: Kind) -> Option<&'static str> {
    let (container, _) = kind.container()?;
    let ready = std::process::Command::new("podman").args(["container", "exists", container]).status().is_ok_and(|s| s.success());
    (!ready).then_some("Pierwszy program tego rodzaju pobierze kilkaset MB potrzebnych plików.")
}

/// Plik z internetu nigdy nie instaluje się bez potwierdzenia.
fn confirm(win: &Rc<Win>, source: &str) {
    // Menedżer plików może podać adres file://.
    let source = gio::File::for_commandline_arg(source).path().map_or_else(|| source.to_string(), |p| p.display().to_string());
    match Kind::from_path(&source) {
        Some(kind) => confirm_kind(win, kind, source),
        None => message(win, "dialog-error-symbolic", "Nieobsługiwany plik", &format!("{source}\n\nObsługiwane: .deb, .rpm, .AppImage, .exe, .msi, .flatpakref i .pkg.tar.zst.")),
    }
}

fn confirm_kind(win: &Rc<Win>, kind: Kind, source: String) {
    win.back.set_visible(true);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 20);
    let info = ops::describe(kind, &source);
    let name = info.as_deref().and_then(|i| i.lines().next()).map_or_else(
        || std::path::Path::new(&source).file_name().map_or_else(|| source.clone(), |n| n.to_string_lossy().into_owned()),
        str::to_string,
    );
    let summary = info.as_deref().and_then(|i| i.lines().nth(1)).unwrap_or_default().to_string();
    body.append(&theme::heading(&format!("Zainstalować {name}?"), &summary));

    let facts = adw::PreferencesGroup::new();
    let row = |title: &str, value: &str| {
        facts.add(&adw::ActionRow::builder().title(title).subtitle(theme::escape(value)).css_classes(["property"]).build());
    };
    row("Rodzaj", kind.label());
    if kind != Kind::Aur {
        row("Plik", &source);
        if let Ok(m) = std::fs::metadata(&source) {
            row("Rozmiar pliku", &glib::format_size(m.len()));
        }
    }
    if let Some(note) = first_use(kind) {
        row("Pierwsze użycie", note);
    }
    body.append(&facts);
    body.append(&gtk::Label::builder().label(warning(kind)).wrap(true).xalign(0.0).css_classes(["crystal-danger"]).build());
    let button = gtk::Button::builder().label("Zainstaluj").css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).build();
    body.append(&button);
    win.view.set_content(Some(&page(&body)));
    win.window.set_default_widget(Some(&button));
    button.grab_focus();
    let win = win.clone();
    button.connect_clicked(move |_| match ops::prepare(&Paths::current(), kind, &source) {
        Err(e) => message(&win, "dialog-error-symbolic", "Nie można zainstalować", &e),
        Ok(plan) => run_tasks(&win, plan.tasks.clone(), move |out| {
            ops::record(&Paths::current(), &plan, &out).map(|r| {
                let mut text = format!("Zainstalowano: {}", r.name);
                if !r.bins.is_empty() {
                    text = format!("{text}. Uruchom w terminalu: {}", r.commands());
                }
                (text, r.launcher())
            })
        }),
    });
}

type Done = Result<(String, Option<String>), String>;

fn run_tasks(win: &Rc<Win>, tasks: Vec<Task>, done: impl FnOnce(Vec<String>) -> Done + 'static) {
    win.back.set_visible(false);
    let progress = TaskView::new();
    let cancel = Cancel::default();
    win.cancel.replace(cancel.clone());
    win.busy.set(true);
    let buttons = gtk::Box::builder().spacing(12).halign(gtk::Align::Center).build();
    let close = gtk::Button::builder().label("Przerwij").css_classes(["pill"]).build();
    buttons.append(&close);
    progress.root.append(&buttons);
    win.view.set_content(Some(&page(&progress.root)));
    let (c, w) = (cancel.clone(), win.clone());
    // Po zakończeniu ten sam przycisk wraca do listy.
    close.connect_clicked(move |_| {
        c.cancel();
        w.busy.set(false);
        home(&w);
    });
    let win = win.clone();
    glib::spawn_future_local(async move {
        let mut output = Vec::new();
        for (i, t) in tasks.iter().enumerate() {
            let fraction = i as f64 / tasks.len() as f64;
            progress.set_step(&t.title, fraction);
            let rx = spawn(&t.argv, None, &cancel);
            while let Ok(ev) = rx.recv().await {
                match ev {
                    Event::Line(l) => {
                        progress.log(&l);
                        output.push(l);
                    }
                    Event::Exit(true) => break,
                    Event::Exit(false) => {
                        progress.set_step(&format!("Nie udało się: {}", t.title), fraction);
                        progress.expand();
                        close.set_label("Wróć do listy");
                        finished(&win, &format!("Nie udało się: {}", t.title));
                        return;
                    }
                }
            }
        }
        match done(output) {
            Ok((text, launcher)) => {
                progress.set_step(&text, 1.0);
                finished(&win, &text);
                if let Some(id) = launcher.filter(|id| gio_app(id).is_some()) {
                    let open = gtk::Button::builder().label("Otwórz").css_classes(["pill", "suggested-action"]).build();
                    open.connect_clicked(move |_| launch(&id));
                    buttons.append(&open);
                }
            }
            Err(e) => {
                progress.set_step(&e, 1.0);
                finished(&win, &e);
            }
        }
        close.set_label("Wróć do listy");
    });
}

/// Po pracy w tle daje znać przez powiadomienia pulpitu.
fn finished(win: &Win, text: &str) {
    // Przerwane przez użytkownika: nie ma o czym powiadamiać.
    if !win.busy.replace(false) {
        return;
    }
    if !win.window.is_active() && let Some(app) = win.window.application() {
        let notification = gio::Notification::new("Amethyst");
        notification.set_body(Some(text));
        app.send_notification(None, &notification);
    }
}

fn gio_app(id: &str) -> Option<gio::AppInfo> {
    gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|i| i == id))
}

fn launch(id: &str) {
    if let Some(app) = gio_app(id) {
        let context = gdk::Display::default().map(|d| d.app_launch_context());
        if let Err(e) = app.launch(&[], context.as_ref()) {
            eprintln!("{id}: {e}");
        }
    }
}

fn home(win: &Rc<Win>) {
    win.back.set_visible(false);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 24);
    body.append(&theme::heading("Amethyst", "Programy z Debiana, Ubuntu, Fedory, Archa i Windows w jednym miejscu."));
    body.append(&drop_zone(win));

    let registry = Registry::load(&Paths::current().registry());
    let list = adw::PreferencesGroup::builder().title("Zainstalowane").build();
    match registry {
        Err(e) => list.set_description(Some(&theme::escape(&e))),
        Ok(reg) if reg.apps.is_empty() => list.set_description(Some("Jeszcze nic. Upuść plik powyżej albo otwórz go dwuklikiem.")),
        Ok(reg) => {
            let update = gtk::Button::builder().label("Aktualizuj wszystkie").css_classes(["flat"]).valign(gtk::Align::Center).build();
            list.set_header_suffix(Some(&update));
            let (w, tasks) = (win.clone(), ops::update(&reg));
            update.connect_clicked(move |_| run_tasks(&w, tasks.clone(), |_| Ok(("Programy są aktualne".into(), None))));
            for rec in reg.apps {
                list.add(&app_row(win, rec));
            }
        }
    }
    body.append(&list);

    let aur = adw::PreferencesGroup::builder().title("Pakiet z AUR").description("Dla zaawansowanych: wpisz nazwę pakietu.").build();
    let entry = adw::EntryRow::builder().title("Nazwa pakietu").show_apply_button(true).build();
    aur.add(&entry);
    body.append(&aur);
    let w = win.clone();
    entry.connect_apply(move |e| {
        let name = e.text().trim().to_string();
        if ops::valid_aur_name(&name) {
            confirm_kind(&w, Kind::Aur, name);
        } else {
            e.add_css_class("error");
        }
    });
    entry.connect_changed(|e| e.remove_css_class("error"));
    win.view.set_content(Some(&page(&body)));
}

fn drop_zone(win: &Rc<Win>) -> gtk::Box {
    let zone = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).css_classes(["crystal-drop"]).build();
    zone.append(&gtk::Image::builder().icon_name("folder-download-symbolic").pixel_size(32).css_classes(["dim-label"]).build());
    zone.append(&gtk::Label::builder().label("Upuść tu plik .deb, .rpm, .AppImage, .exe lub .msi").wrap(true).justify(gtk::Justification::Center).build());
    let choose = gtk::Button::builder().label("Wybierz plik").css_classes(["pill", "suggested-action"]).halign(gtk::Align::Center).build();
    zone.append(&choose);
    let w = win.clone();
    choose.connect_clicked(move |_| {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Programy"));
        for suffix in ["deb", "rpm", "appimage", "exe", "msi", "flatpakref", "zst"] {
            filter.add_suffix(suffix);
        }
        let dialog = gtk::FileDialog::builder().title("Wybierz program").default_filter(&filter).build();
        let window = w.window.clone();
        let w = w.clone();
        dialog.open(Some(&window), gio::Cancellable::NONE, move |file| {
            if let Some(path) = file.ok().and_then(|f| f.path()) {
                confirm(&w, &path.display().to_string());
            }
        });
    });
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    let w = win.clone();
    target.connect_drop(move |_, value, _, _| {
        let path = value.get::<gdk::FileList>().ok().and_then(|l| l.files().first().and_then(|f| f.path()));
        if let Some(p) = &path {
            confirm(&w, &p.display().to_string());
        }
        path.is_some()
    });
    zone.add_controller(target);
    zone
}

fn app_row(win: &Rc<Win>, rec: Record) -> adw::ActionRow {
    let subtitle = if rec.bins.is_empty() { rec.kind.label().to_string() } else { format!("{} · w terminalu: {}", rec.kind.label(), rec.commands()) };
    let row = adw::ActionRow::builder().title(theme::escape(&rec.name)).subtitle(theme::escape(&subtitle)).build();
    let app = rec.launcher().and_then(|id| gio_app(&id).map(|a| (id, a)));
    let icon = gtk::Image::builder().pixel_size(32).icon_name("application-x-executable").build();
    if let Some((id, info)) = app {
        if let Some(i) = info.icon() {
            icon.set_from_gicon(&i);
        }
        let open = gtk::Button::builder().label("Otwórz").valign(gtk::Align::Center).build();
        open.connect_clicked(move |_| launch(&id));
        row.add_suffix(&open);
    }
    row.add_prefix(&icon);
    let windows = rec.kind == Kind::Windows;
    let remove = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(if windows { "Odinstaluj w Bottles" } else { "Odinstaluj" })
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    row.add_suffix(&remove);
    let win = win.clone();
    remove.connect_clicked(move |_| ask_remove(&win, rec.clone()));
    row
}

fn ask_remove(win: &Rc<Win>, rec: Record) {
    let text = if rec.kind == Kind::Windows { "Otworzy się Bottles: usuń tam program. Z tej listy zniknie od razu." } else { "Program zostanie usunięty. Jego pliki w katalogu domowym zostaną." };
    let dialog = adw::AlertDialog::new(Some(&format!("Odinstalować {}?", rec.name)), Some(text));
    dialog.add_responses(&[("no", "Anuluj"), ("yes", "Odinstaluj")]);
    dialog.set_response_appearance("yes", adw::ResponseAppearance::Destructive);
    let w = win.clone();
    dialog.connect_response(Some("yes"), move |_, _| {
        let rec = rec.clone();
        run_tasks(&w, ops::removal(&rec), move |_| {
            let path = Paths::current().registry();
            let mut reg = Registry::load(&path)?;
            if reg.take(&rec.id).is_some() {
                reg.save(&path)?;
            }
            Ok((format!("Usunięto: {}", rec.name), None))
        });
    });
    dialog.present(Some(&win.window));
}
