//! Okno Amethyst: instalacja pliku, postęp i lista tego, co zainstalowano z plików.
//! Wygląd według CrystalOS/docs/design/calcite/STYL.md.

use crate::dock;
use crate::ops::{self, Kind, Message, Record};
use crate::task::{Cancel, Event, spawn};
use calcite::dialog::{AlertDialog, ResponseAppearance};
use calcite::ui::{self, Kind as Button};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::process::ExitCode;
use std::rc::Rc;

const APP_ID: &str = "dev.crystalde.Amethyst";
const GEM: &[u8] = include_bytes!("../data/gem.svg");
const FOLDER: &[u8] = include_bytes!("../data/folder.svg");
const CSS: &str = include_str!("style.css");

struct Win {
    window: gtk::ApplicationWindow,
    body: gtk::Box,
    back: gtk::Button,
    accent: String,
    /// Trwające polecenie; zamknięcie okna je przerywa.
    cancel: std::cell::RefCell<Cancel>,
    busy: std::cell::Cell<bool>,
    /// Zmienia się z każdym ekranem: spóźniona odpowiedź z tła nie przykrywa nowszego.
    screen: std::cell::Cell<u32>,
}

pub enum Open {
    List,
    File(String),
    /// Identyfikator wpisu z menu programów.
    Uninstall(String),
}

pub fn run(open: Open) -> ExitCode {
    let app = gtk::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::NON_UNIQUE).build();
    let theme = Rc::new(std::cell::OnceCell::new());
    let loaded = theme.clone();
    app.connect_startup(move |_| {
        let Some(display) = gdk::Display::default() else { return };
        let user = calcite::theme::user_theme();
        calcite::theme::apply(&display, &user);
        let css = gtk::CssProvider::new();
        css.load_from_string(CSS);
        gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        let _ = loaded.set(user.accent);
    });
    app.connect_activate(move |app| {
        let window = gtk::ApplicationWindow::builder().application(app).title("Amethyst").css_classes(["cl-window"]).build();
        // Sam plik dostaje szersze okno (ikona i folder obok siebie).
        let (width, height) = if matches!(open, Open::File(_)) { (600, 500) } else { (460, 580) };
        window.set_default_size(width, height);
        window.set_titlebar(Some(&gtk::Box::builder().visible(false).build()));

        let bar = ui::row(8);
        bar.add_css_class("cl-toolbar");
        bar.append(&gtk::WindowControls::new(gtk::PackType::Start));
        let back = ui::icon_button("go-previous-symbolic", "Wróć");
        back.set_visible(false);
        bar.append(&back);
        bar.append(&ui::spacer());
        let menu = gio::Menu::new();
        menu.append(Some("Zainstaluj z pliku…"), Some("win.open"));
        menu.append(Some("Pakiet z AUR…"), Some("win.aur"));
        menu.append(Some("Aktualizuj programy"), Some("win.update"));
        bar.append(&gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text("Więcej").menu_model(&menu).primary(true).css_classes(["cl-icon"]).build());
        let handle = gtk::WindowHandle::new();
        handle.set_child(Some(&bar));
        let body = ui::column(0);
        body.set_vexpand(true);
        let all = ui::column(0);
        all.append(&handle);
        all.append(&body);
        window.set_child(Some(&all));

        let win = Rc::new(Win {
            window,
            body,
            back,
            accent: theme.get().cloned().unwrap_or_else(|| calcite::theme::DEFAULT_ACCENT.into()),
            cancel: Default::default(),
            busy: Default::default(),
            screen: Default::default(),
        });
        actions(&win);
        drop_files(&win);
        let w = win.clone();
        win.back.connect_clicked(move |_| home(&w));
        let w = win.clone();
        win.window.connect_close_request(move |_| {
            if !w.busy.get() {
                return glib::Propagation::Proceed;
            }
            let dialog = AlertDialog::builder().heading("Przerwać instalację?").body("Trwa praca. Zamknięcie okna ją przerwie.").build();
            dialog.add_response("no", "Zostaw");
            dialog.add_response("yes", "Przerwij");
            dialog.set_response_appearance("yes", ResponseAppearance::Destructive);
            let win = w.clone();
            dialog.connect_response(None, move |_, response| {
                if response == "yes" {
                    win.busy.set(false);
                    win.cancel.borrow().cancel();
                    win.window.close();
                }
            });
            dialog.present(Some(&w.window));
            glib::Propagation::Stop
        });
        match &open {
            Open::File(f) => confirm(&win, f),
            Open::Uninstall(_) => installed(&win),
            Open::List => home(&win),
        }
        win.window.present();
        if let Open::Uninstall(id) = &open {
            uninstall(&win, id.clone());
        }
    });
    if app.run_with_args::<String>(&[]) == glib::ExitCode::SUCCESS { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Pokazuje ekran (treść i ewentualna stopka) i zwraca jego numer.
fn show(win: &Win, content: &gtk::Box, footer: Option<&gtk::Box>, back: bool) -> u32 {
    win.back.set_visible(back);
    while let Some(child) = win.body.first_child() {
        win.body.remove(&child);
    }
    content.add_css_class("am-body");
    let scroll = gtk::ScrolledWindow::builder().child(content).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    win.body.append(&scroll);
    if let Some(footer) = footer {
        footer.add_css_class("cl-footer");
        win.body.append(footer);
    }
    win.screen.set(win.screen.get() + 1);
    win.screen.get()
}

fn centered() -> gtk::Box {
    let b = ui::column(8);
    b.set_valign(gtk::Align::Center);
    b.set_vexpand(true);
    b
}

fn label(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder().label(text).wrap(true).max_width_chars(46).justify(gtk::Justification::Center).css_classes([class]).build()
}

fn picture(svg: &'static [u8], width: i32, height: i32) -> gtk::Image {
    let image = gtk::Image::builder().pixel_size(width.max(height)).halign(gtk::Align::Center).build();
    if let Ok(texture) = gdk::Texture::from_bytes(&glib::Bytes::from_static(svg)) {
        image.set_paintable(Some(&texture));
    }
    image
}

/// Ikona programu z pliku albo z motywu.
fn app_icon(path: Option<&str>, size: i32) -> gtk::Image {
    let image = gtk::Image::builder().icon_name("application-x-executable").pixel_size(size).halign(gtk::Align::Center).build();
    if let Some(path) = path {
        image.set_from_file(Some(path));
    }
    image
}

/// Stopka z przyciskami po prawej.
fn footer(left: Option<&gtk::Widget>, buttons: &[&gtk::Button]) -> gtk::Box {
    let f = ui::row(8);
    if let Some(left) = left {
        f.append(left);
    }
    f.append(&ui::spacer());
    for button in buttons {
        f.append(*button);
    }
    f
}

fn close_button(win: &Rc<Win>, text: &str) -> gtk::Button {
    let button = ui::button(text, Button::Tonal);
    let w = win.clone();
    button.connect_clicked(move |_| w.window.close());
    button
}

/// Coś poszło nie tak: znak, tytuł, jedno zdanie i ewentualnie dziennik.
fn failure(win: &Rc<Win>, title: &str, text: &str, log: Option<&gtk::Widget>) {
    let body = centered();
    let mark = gtk::Image::builder().icon_name("dialog-warning-symbolic").pixel_size(40).halign(gtk::Align::Center).css_classes(["am-warn"]).build();
    body.append(&mark);
    body.append(&label(title, "cl-heading"));
    body.append(&label(text, "cl-body"));
    if let Some(log) = log {
        body.append(log);
    }
    let other = ui::button("Wybierz inny plik", Button::Primary);
    other.set_action_name(Some("win.open"));
    show(win, &body, Some(&footer(None, &[&close_button(win, "Zamknij"), &other])), true);
}

fn message(win: &Rc<Win>, title: &str, text: &str) {
    failure(win, title, text, None);
}

/// Ekran startowy: miejsce na plik i przejście do listy.
fn home(win: &Rc<Win>) {
    let drop = centered();
    drop.add_css_class("am-drop");
    drop.append(&picture(GEM, 104, 104));
    let title = label("Zainstaluj program z pliku", "cl-heading");
    title.set_margin_top(14);
    drop.append(&title);
    drop.append(&label("Upuść plik w tym oknie\nalbo otwórz go dwuklikiem w Plikach.", "cl-body"));
    let choose = ui::button("Wybierz plik…", Button::Primary);
    choose.set_halign(gtk::Align::Center);
    choose.set_margin_top(14);
    choose.set_action_name(Some("win.open"));
    drop.append(&choose);
    let chips = ui::row(6);
    chips.set_halign(gtk::Align::Center);
    chips.set_margin_top(20);
    for name in ["AppImage", "Flatpak", "deb", "rpm", "exe"] {
        let chip = label(name, "cl-dim");
        chip.add_css_class("am-chip");
        chips.append(&chip);
    }
    drop.append(&chips);

    let group = ui::group();
    let tile = ui::tile("view-grid-symbolic", "violet", 30);
    let link = ui::link(Some(tile.upcast_ref()), "Zainstalowane z plików", "Zobacz i odinstaluj");
    let w = win.clone();
    link.connect_clicked(move |_| installed(&w));
    ui::push(&group, &link);
    let body = ui::column(12);
    body.append(&drop);
    body.append(&group);
    show(win, &body, None, false);
}

/// Gdy `lpm` nie ma nic do dodania o tym rodzaju.
fn warning(kind: Kind) -> &'static str {
    match kind {
        Kind::Aur => "Pakiety AUR tworzą użytkownicy i nikt ich nie weryfikuje.",
        Kind::Flatpak => "Program ma dostęp tylko do tego, na co pozwala jego paczka.",
        _ => "Instaluj tylko programy, którym ufasz: widzą Twoje pliki.",
    }
}

/// Plik z internetu nigdy nie instaluje się bez potwierdzenia.
fn confirm(win: &Rc<Win>, source: &str) {
    // Menedżer plików może podać adres file://.
    let source = gio::File::for_commandline_arg(source).path().map_or_else(|| source.to_string(), |p| p.display().to_string());
    match Kind::from_path(&source) {
        Some(kind) => confirm_kind(win, kind, source),
        None => message(win, "Tego pliku nie zainstaluję", "Umiem: .deb, .rpm, .AppImage, .exe, .msi, .flatpakref i .pkg.tar.zst."),
    }
}

/// `lpm` sprawdza plik w tle, a okno od razu pokazuje, że coś się dzieje.
fn confirm_kind(win: &Rc<Win>, kind: Kind, source: String) {
    if win.busy.get() {
        return;
    }
    let body = centered();
    body.append(&gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).halign(gtk::Align::Center).build());
    body.append(&label("Sprawdzam plik…", "cl-section"));
    let screen = show(win, &body, None, true);
    let win = win.clone();
    glib::spawn_future_local(async move {
        let file = source.clone();
        let plan = gio::spawn_blocking(move || if kind == Kind::Aur { Ok(ops::Plan::default()) } else { ops::plan(&file) }).await;
        if win.screen.get() != screen {
            return;
        }
        match plan {
            Ok(Ok(plan)) => offer(&win, kind, source, plan),
            Ok(Err(e)) => message(&win, "Nie można zainstalować", &e),
            Err(_) => message(&win, "Nie można zainstalować", "Sprawdzanie pliku się nie udało."),
        }
    });
}

/// Ikona po lewej, „Aplikacje” po prawej. Przeciągnięcie i przycisk robią to samo.
fn offer(win: &Rc<Win>, kind: Kind, source: String, plan: ops::Plan) {
    let info = plan.description;
    let name = info.as_deref().and_then(|i| i.lines().next()).map_or_else(
        || std::path::Path::new(&source).file_stem().map_or_else(|| source.clone(), |n| n.to_string_lossy().into_owned()),
        str::to_string,
    );
    let mut facts = vec![kind.label().to_string()];
    if let Ok(m) = std::fs::metadata(&source) {
        facts.push(glib::format_size(m.len()).to_string());
    }
    let body = centered();
    body.append(&label(&name, "cl-heading"));
    body.append(&label(&facts.join(" · "), "cl-dim"));

    let slot = |image: &gtk::Image, text: &str| {
        let b = ui::column(10);
        b.add_css_class("am-slot");
        b.set_size_request(150, -1);
        image.set_size_request(128, 128);
        b.append(image);
        let l = gtk::Label::builder().label(text).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(16).css_classes(["cl-name"]).build();
        b.append(&l);
        b
    };
    let icon = app_icon(plan.icon.as_deref(), 104);
    let app = slot(&icon, &name);
    app.add_css_class("am-source");
    app.set_cursor_from_name(Some("grab"));
    let drag = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).build();
    drag.connect_prepare(|_, _, _| Some(gdk::ContentProvider::for_value(&"install".to_value())));
    let (picture_of, whole) = (icon.downgrade(), app.downgrade());
    drag.connect_drag_begin(move |s, _| {
        if let Some(widget) = picture_of.upgrade() {
            // zatrzymany obraz: oryginał za chwilę przygaśnie
            let paintable = gtk::WidgetPaintable::new(Some(&widget)).current_image();
            s.set_icon(Some(&paintable), 64, 54);
        }
        if let Some(app) = whole.upgrade() {
            app.add_css_class("dragging");
        }
    });
    let whole = app.downgrade();
    drag.connect_drag_end(move |_, _, _| {
        if let Some(app) = whole.upgrade() {
            app.remove_css_class("dragging");
        }
    });
    app.add_controller(drag);

    let folder = slot(&picture(FOLDER, 128, 108), "Aplikacje");
    folder.add_css_class("am-target");
    let arrows = ui::row(2);
    arrows.set_valign(gtk::Align::Center);
    for class in ["first", "second", "third"] {
        let arrow = gtk::Image::from_icon_name("go-next-symbolic");
        arrow.set_css_classes(&["am-arrow", class]);
        arrows.append(&arrow);
    }
    let stage = ui::row(20);
    stage.set_halign(gtk::Align::Center);
    stage.set_margin_top(24);
    stage.set_margin_bottom(20);
    stage.append(&app);
    stage.append(&arrows);
    stage.append(&folder);
    body.append(&stage);

    let mode = ops::classify_install(&source, plan.replaces.as_deref());
    let hint = match &mode {
        ops::InstallMode::Fresh => "Przeciągnij ikonę do Aplikacji, żeby zainstalować".to_string(),
        ops::InstallMode::Update { old, new } => {
            format!("Aktualizacja: {old} → {new}. Przeciągnij do Aplikacji, żeby zastąpić starszą wersję.")
        }
        ops::InstallMode::Downgrade { old, new } => {
            format!("Uwaga: cofasz wersję ({old} → {new}). To może być niekompatybilne z Twoimi danymi.")
        }
        ops::InstallMode::Same(ver) => {
            format!("Ta sama wersja ({ver}) jest już zainstalowana.")
        }
    };
    body.append(&label(&hint, "cl-body"));
    if matches!(mode, ops::InstallMode::Downgrade { .. }) {
        let warn = label("Zalecamy zainstalowanie obok albo pozostanie przy obecnej wersji.", "cl-small");
        warn.add_css_class("warning");
        body.append(&warn);
    } else {
        body.append(&label(plan.warning.as_deref().unwrap_or(warning(kind)), "cl-small"));
    }

    let install_primary = {
        let (win, name, source, icon) = (win.clone(), name.clone(), source.clone(), plan.icon.clone());
        Rc::new(move || install(&win, kind, &source, &name, icon.as_deref(), None))
    };
    let primary_label = match &mode {
        ops::InstallMode::Fresh => "Zainstaluj",
        ops::InstallMode::Update { .. } => "Zaktualizuj",
        ops::InstallMode::Downgrade { .. } => "Zainstaluj starszą",
        ops::InstallMode::Same(_) => "Już zainstalowano",
    };
    let button = ui::button(primary_label, Button::Primary);
    if matches!(mode, ops::InstallMode::Same(_)) {
        button.set_sensitive(false);
    } else {
        let go = install_primary.clone();
        button.connect_clicked(move |_| go());
    }
    let cancel = close_button(win, "Anuluj");
    let once = ui::button("Uruchom raz", Button::Ghost);
    let (w, file) = (win.clone(), source.clone());
    once.connect_clicked(move |_| match run_once(&file) {
        Ok(()) => w.window.close(),
        Err(e) => message(&w, "Nie udało się uruchomić", &e.to_string()),
    });

    // Mały przycisk dodatkowy: „Zainstaluj obok” (update/downgrade) albo „Nadpisz” (ta sama wersja).
    let extra_btn: Option<gtk::Button> = match &mode {
        ops::InstallMode::Update { new, .. } | ops::InstallMode::Downgrade { new, .. } => {
            let b = ui::button("Zainstaluj obok", Button::Ghost);
            b.add_css_class("small");
            let (win, name, source, icon, suffix) = (
                win.clone(),
                name.clone(),
                source.clone(),
                plan.icon.clone(),
                new.clone(),
            );
            b.connect_clicked(move |_| install(&win, kind, &source, &name, icon.as_deref(), Some(&suffix)));
            Some(b)
        }
        ops::InstallMode::Same(_) => {
            let b = ui::button("Nadpisz", Button::Ghost);
            b.add_css_class("small");
            let go = install_primary.clone();
            b.connect_clicked(move |_| go());
            Some(b)
        }
        ops::InstallMode::Fresh => None,
    };

    let left = (kind == Kind::AppImage).then(|| once.upcast_ref::<gtk::Widget>());
    if let Some(ref extra) = extra_btn {
        show(win, &body, Some(&footer(left, &[&cancel, extra, &button])), true);
    } else {
        show(win, &body, Some(&footer(left, &[&cancel, &button])), true);
    }
    if button.is_sensitive() {
        win.window.set_default_widget(Some(&button));
        button.grab_focus();
    } else if let Some(ref extra) = extra_btn {
        extra.grab_focus();
    }

    let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
    let allow_drop = !matches!(mode, ops::InstallMode::Same(_));
    target.connect_drop(move |_, value, _, _| {
        let ours = allow_drop && value.get::<String>().is_ok_and(|v| v == "install");
        if ours {
            // po zakończeniu przeciągania, bo ekran z ikoną zaraz zniknie
            let go = install_primary.clone();
            glib::idle_add_local_once(move || go());
        }
        ours
    });
    folder.add_controller(target);
}

fn run_once(file: &str) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = std::fs::metadata(file)?.permissions();
    permissions.set_mode(permissions.mode() | 0o100);
    std::fs::set_permissions(file, permissions)?;
    std::process::Command::new(file).spawn().map(drop)
}

fn install(win: &Rc<Win>, kind: Kind, source: &str, name: &str, icon: Option<&str>, alongside: Option<&str>) {
    if win.busy.get() {
        return;
    }
    let (fallback, icon) = (name.to_string(), icon.map(str::to_string));
    let title = format!("Instaluję {name}");
    let shown = icon.clone();
    let args = match alongside {
        Some(suffix) => ops::install_alongside(kind, source, suffix),
        None => ops::install(kind, source),
    };
    run_lpm(win, args, &title, shown.as_deref(), move |win, id, name, _| {
        let name = if name.is_empty() { fallback } else { name };
        let record = ops::list().ok().and_then(|l| l.into_iter().find(|r| r.id == id));
        let mut text = "Znajdziesz go w menu programów.".to_string();
        if let Some(r) = record.as_ref().filter(|r| !r.commands.is_empty()) {
            text = format!("Działa w terminalu: {}", r.commands);
        }
        finished_page(win, &format!("{name} jest gotowy"), &text, record.and_then(|r| r.desktop), icon.as_deref());
    });
}

fn finished_page(win: &Rc<Win>, title: &str, text: &str, desktop: Option<String>, icon: Option<&str>) {
    let body = centered();
    let app = desktop.as_deref().and_then(gio_app);
    let image = app_icon(icon, 104);
    if icon.is_none() {
        match app.as_ref().and_then(|a| a.icon()) {
            Some(i) => image.set_from_gicon(&i),
            None => image.set_icon_name(Some("object-select-symbolic")),
        }
    }
    let mark = gtk::Overlay::builder().halign(gtk::Align::Center).build();
    mark.set_child(Some(&image));
    mark.add_overlay(&gtk::Image::builder().icon_name("object-select-symbolic").halign(gtk::Align::End).valign(gtk::Align::End).css_classes(["am-badge"]).build());
    body.append(&mark);
    let heading = label(title, "cl-heading");
    heading.set_margin_top(10);
    body.append(&heading);
    body.append(&label(text, "cl-body"));

    let mut buttons = vec![close_button(win, "Zamknij")];
    if let Some(id) = desktop.filter(|_| app.is_some()) {
        if dock::can_pin(&dock::config(), &id) {
            let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
            let group = ui::group();
            group.set_margin_top(14);
            let row = ui::item(None, "Przypnij do docka", "", Some(switch.upcast_ref()));
            ui::push(&group, &row);
            body.append(&group);
            let pin = id.clone();
            // przypięcie jest od razu; odpiąć można z docka
            switch.connect_active_notify(move |s| {
                if !s.is_active() || !s.is_sensitive() {
                    return;
                }
                if let Err(e) = dock::pin(&dock::config(), &pin) {
                    s.set_active(false);
                    s.set_tooltip_text(Some(&format!("Nie udało się: {e}")));
                } else {
                    s.set_sensitive(false);
                }
            });
        }
        let open = ui::button("Otwórz", Button::Primary);
        let w = win.clone();
        open.connect_clicked(move |_| {
            launch(&id);
            w.window.close();
        });
        buttons.push(open);
    }
    let buttons: Vec<&gtk::Button> = buttons.iter().collect();
    show(win, &body, Some(&footer(None, &buttons)), true);
}

type Done = Box<dyn FnOnce(&Rc<Win>, String, String, bool)>;

/// Dziennik schowany pod „Szczegóły”.
fn log_view() -> (gtk::Expander, gtk::TextBuffer) {
    let view = gtk::TextView::builder().editable(false).monospace(true).wrap_mode(gtk::WrapMode::WordChar).css_classes(["am-log"]).build();
    let scroll = gtk::ScrolledWindow::builder().child(&view).min_content_height(120).min_content_width(320).build();
    scroll.add_css_class("cl-card");
    let details = gtk::Expander::builder().label("Szczegóły").child(&scroll).halign(gtk::Align::Center).margin_top(12).build();
    (details, view.buffer())
}

fn append(buffer: &gtk::TextBuffer, line: &str) {
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, line);
    buffer.insert(&mut end, "\n");
    // Dziennik nie rośnie bez końca.
    if buffer.line_count() > 2000 {
        let mut start = buffer.start_iter();
        if let Some(mut cut) = buffer.iter_at_line(500) {
            buffer.delete(&mut start, &mut cut);
        }
    }
}

fn run_lpm(win: &Rc<Win>, argv: Vec<String>, title: &str, icon: Option<&str>, done: impl FnOnce(&Rc<Win>, String, String, bool) + 'static) {
    let done: Done = Box::new(done);
    let cancel = Cancel::default();
    win.cancel.replace(cancel.clone());
    win.busy.set(true);

    let body = centered();
    let ring = calcite::ring::Ring::new(164, &win.accent, &app_icon(icon, 96));
    body.append(&ring.root);
    let heading = label(title, "cl-heading");
    heading.set_margin_top(14);
    body.append(&heading);
    let step = label("Przygotowuję…", "cl-body");
    body.append(&step);
    let (details, log) = log_view();
    body.append(&details);
    let stop = ui::button("Anuluj", Button::Tonal);
    let (c, w) = (cancel.clone(), win.clone());
    stop.connect_clicked(move |_| {
        c.cancel();
        w.busy.set(false);
        home(&w);
    });
    let bottom = ui::row(0);
    stop.set_hexpand(true);
    stop.set_halign(gtk::Align::Center);
    bottom.append(&stop);
    show(win, &body, Some(&bottom), false);

    let win = win.clone();
    glib::spawn_future_local(async move {
        let screen = win.screen.get();
        let rx = spawn(&argv, None, &cancel);
        let (mut result, mut error) = (None, None);
        let mut at = String::new();
        while let Ok(ev) = rx.recv().await {
            match ev {
                Event::Line(l) => match ops::message(&l) {
                    Message::Step { title: t, index, total } => {
                        ring.set_fraction(index.saturating_sub(1) as f64 / total.max(1) as f64);
                        step.set_text(&t);
                        at = t;
                    }
                    Message::Log(l) => append(&log, &l),
                    Message::Done { id, name, kept } => result = Some((id, name, kept)),
                    Message::Failed(e) => {
                        append(&log, &e);
                        error = Some(e);
                    }
                },
                Event::Exit(ok) => {
                    // kod 3: aktualizacja pominęła zepsutą wersję, to nie jest błąd programów
                    if !ok && error.is_none() {
                        error = Some(format!("Nie udało się: {at}"));
                    }
                    break;
                }
            }
        }
        // Przerwane: użytkownik jest już gdzie indziej.
        if win.screen.get() != screen {
            return;
        }
        if let Some(e) = error {
            finished(&win, &e);
            body.remove(&details);
            failure(&win, "Nie udało się", &e, Some(details.upcast_ref()));
        } else {
            let (id, name, kept) = result.unwrap_or_default();
            finished(&win, "Gotowe");
            done(&win, id, name, kept);
        }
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

fn actions(win: &Rc<Win>) {
    let add = |name: &str, run: fn(&Rc<Win>)| {
        let action = gio::SimpleAction::new(name, None);
        let w = win.clone();
        action.connect_activate(move |_, _| {
            if !w.busy.get() {
                run(&w);
            }
        });
        win.window.add_action(&action);
    };
    add("open", choose_file);
    add("aur", ask_aur);
    add("update", |win| {
        run_lpm(win, ops::update(), "Aktualizuję programy", None, |win, _, _, _| finished_page(win, "Gotowe", "Programy są aktualne.", None, None))
    });
}

fn choose_file(win: &Rc<Win>) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Programy"));
    for suffix in ["deb", "rpm", "appimage", "exe", "msi", "flatpakref", "zst"] {
        filter.add_suffix(suffix);
    }
    let dialog = gtk::FileDialog::builder().title("Wybierz program").default_filter(&filter).build();
    let window = win.window.clone();
    let win = win.clone();
    dialog.open(Some(&window), gio::Cancellable::NONE, move |file| {
        if let Some(path) = file.ok().and_then(|f| f.path()) {
            confirm(&win, &path.display().to_string());
        }
    });
}

fn ask_aur(win: &Rc<Win>) {
    let entry = gtk::Entry::builder().placeholder_text("Nazwa pakietu").activates_default(true).css_classes(["cl-field"]).build();
    let dialog = AlertDialog::builder().heading("Pakiet z AUR").body("Dla zaawansowanych.").build();
    dialog.set_extra_child(Some(&entry));
    dialog.add_response("no", "Anuluj");
    dialog.add_response("yes", "Dalej");
    dialog.set_response_appearance("yes", ResponseAppearance::Suggested);
    dialog.set_default_response(Some("yes"));
    let w = win.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "yes" {
            return;
        }
        let name = entry.text().trim().to_string();
        if ops::valid_aur_name(&name) {
            confirm_kind(&w, Kind::Aur, name);
        } else {
            message(&w, "Zła nazwa pakietu", &name);
        }
    });
    dialog.present(Some(&win.window));
}

/// Plik można upuścić w dowolne miejsce okna.
fn drop_files(win: &Rc<Win>) {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    let w = win.clone();
    target.connect_drop(move |_, value, _, _| {
        let path = value.get::<gdk::FileList>().ok().and_then(|l| l.files().first().and_then(|f| f.path()));
        if let Some(p) = path.as_ref().filter(|_| !w.busy.get()) {
            confirm(&w, &p.display().to_string());
        }
        path.is_some()
    });
    win.window.add_controller(target);
}

/// Sprawdza w tle, czym jest wpis z menu, i pyta o odinstalowanie.
fn uninstall(win: &Rc<Win>, id: String) {
    let win = win.clone();
    glib::spawn_future_local(async move {
        match gio::spawn_blocking(move || ops::installed(&id)).await {
            Ok(Some(rec)) => ask_remove(&win, rec),
            _ => {
                let dialog = AlertDialog::builder().heading("Tego nie odinstaluję").body("To część systemu albo program spoza Amethyst i Flatpaka.").build();
                dialog.add_response("ok", "OK");
                dialog.present(Some(&win.window));
            }
        }
    });
}

/// Tylko to, co zainstalowano przez `lpm`; reszta programów jest w menu i w Sklepie.
fn installed(win: &Rc<Win>) {
    let body = ui::column(4);
    body.append(&ui::label("Zainstalowane z plików", "cl-heading"));
    body.append(&ui::label("Programy ze Sklepu są w Sklepie.", "cl-body"));
    let holder = ui::column(0);
    holder.set_margin_top(14);
    holder.set_vexpand(true);
    holder.append(&gtk::Spinner::builder().spinning(true).halign(gtk::Align::Center).build());
    body.append(&holder);
    let screen = show(win, &body, None, true);
    let win = win.clone();
    glib::spawn_future_local(async move {
        let records = gio::spawn_blocking(ops::list).await;
        if win.screen.get() != screen {
            return;
        }
        while let Some(child) = holder.first_child() {
            holder.remove(&child);
        }
        match records {
            Ok(Ok(records)) if records.is_empty() => {
                holder.append(&ui::empty_state("view-grid-symbolic", "Nic tu jeszcze nie ma", "Programy zainstalowane z plików pojawią się na tej liście."));
            }
            Ok(Ok(records)) => {
                let group = ui::group();
                for rec in records {
                    ui::push(&group, &record_row(&win, rec));
                }
                holder.append(&group);
            }
            Ok(Err(e)) => holder.append(&ui::empty_state("dialog-warning-symbolic", "Nie mogę odczytać listy", &e)),
            Err(_) => holder.append(&ui::empty_state("dialog-warning-symbolic", "Nie mogę odczytać listy", "")),
        }
    });
}

fn record_row(win: &Rc<Win>, rec: Record) -> gtk::Box {
    let icon = app_icon(None, 36);
    let app = rec.desktop.as_deref().and_then(gio_app);
    if let Some(i) = app.as_ref().and_then(|a| a.icon()) {
        icon.set_from_gicon(&i);
    } else if rec.desktop.is_none() {
        icon.set_icon_name(Some("utilities-terminal"));
    }
    let mut about = rec.kind.label().to_string();
    if rec.desktop.is_none() && !rec.commands.is_empty() {
        about = format!("{about} · w terminalu: {}", rec.commands);
    }
    let remove = ui::button("Odinstaluj", Button::Danger);
    remove.add_css_class("small");
    let row = ui::item(Some(icon.upcast_ref()), &rec.name, &about, Some(remove.upcast_ref()));
    let w = win.clone();
    remove.connect_clicked(move |_| ask_remove(&w, rec.clone()));
    row
}

fn ask_remove(win: &Rc<Win>, rec: Record) {
    if win.busy.get() {
        return;
    }
    let text = if rec.kind == Kind::Windows { "Otworzy się Bottles: usuń tam program." } else { "Program zostanie usunięty. Jego pliki w katalogu domowym zostaną." };
    let dialog = AlertDialog::builder().heading(format!("Odinstalować {}?", rec.name)).body(text).build();
    dialog.add_response("no", "Anuluj");
    dialog.add_response("yes", "Odinstaluj");
    dialog.set_response_appearance("yes", ResponseAppearance::Destructive);
    let w = win.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "yes" {
            return;
        }
        let name = rec.name.clone();
        run_lpm(&w, ops::remove(&rec), &format!("Usuwam {name}"), None, move |win, _, _, kept| {
            let text = if kept { "Dokończ usuwanie w Bottles.".to_string() } else { format!("{name} został usunięty.") };
            finished_page(win, "Gotowe", &text, None, None);
        });
    });
    dialog.present(Some(&win.window));
}
