//! Okno Amethyst: Twoje aplikacje, instalacja z pliku i postęp.

use crate::dock;
use crate::ops::{self, Kind, Message, Record};
use crate::task::{Cancel, Event, TaskView, spawn};
use crate::theme;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::process::ExitCode;
use std::rc::Rc;

const APP_ID: &str = "dev.crystalde.Amethyst";
const AKSEL: &[u8] = include_bytes!("../data/aksel.png");

struct Win {
    window: adw::ApplicationWindow,
    view: adw::ToolbarView,
    back: gtk::Button,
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
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_startup(|_| theme::install());
    app.connect_activate(move |app| {
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        let back = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text("Wróć do aplikacji").visible(false).build();
        header.pack_start(&back);
        let menu = gio::Menu::new();
        menu.append(Some("Zainstaluj z pliku…"), Some("win.open"));
        menu.append(Some("Pakiet z AUR…"), Some("win.aur"));
        menu.append(Some("Aktualizuj programy"), Some("win.update"));
        header.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").tooltip_text("Więcej").menu_model(&menu).primary(true).build());
        view.add_top_bar(&header);
        let window = adw::ApplicationWindow::builder().application(app).title("Amethyst").default_width(480).default_height(640).width_request(360).height_request(320).content(&view).build();
        let win = Rc::new(Win { window, view, back, cancel: Default::default(), busy: Default::default(), screen: Default::default() });
        actions(&win);
        drop_files(&win);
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
            uninstall(&win, id.clone());
        }
    });
    if app.run_with_args::<String>(&[]) == glib::ExitCode::SUCCESS { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}


fn page(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder().maximum_size(560).child(content).margin_top(8).margin_bottom(20).margin_start(16).margin_end(16).build();
    gtk::ScrolledWindow::builder().child(&clamp).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build()
}

/// Pokazuje ekran i zwraca jego numer.
fn show(win: &Win, content: &impl IsA<gtk::Widget>, back: bool) -> u32 {
    win.back.set_visible(back);
    win.view.set_content(Some(content));
    win.screen.set(win.screen.get() + 1);
    win.screen.get()
}

fn centered() -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).valign(gtk::Align::Center).vexpand(true).build()
}

fn label(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder().label(text).wrap(true).justify(gtk::Justification::Center).css_classes([class]).build()
}

fn pill(text: &str, class: &str) -> gtk::Button {
    let button = gtk::Button::builder().label(text).halign(gtk::Align::Center).css_classes(["pill"]).build();
    if !class.is_empty() {
        button.add_css_class(class);
    }
    button
}

/// Aksel ze znaczkiem, tytuł i jedno zdanie.
fn hero(icon: &str, class: &str, title: &str, text: &str) -> gtk::Box {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).css_classes(["am-hero"]).build();
    let overlay = gtk::Overlay::builder().halign(gtk::Align::Center).build();
    let aksel = gtk::Image::builder().pixel_size(140).build();
    if let Ok(texture) = gdk::Texture::from_bytes(&glib::Bytes::from_static(AKSEL)) {
        aksel.set_paintable(Some(&texture));
    }
    overlay.set_child(Some(&aksel));
    let badge = gtk::Image::builder().icon_name(icon).css_classes(["am-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).build();
    if !class.is_empty() {
        badge.add_css_class(class);
    }
    overlay.add_overlay(&badge);
    b.append(&overlay);
    b.append(&label(title, "title-1"));
    b.append(&label(text, "dim-label"));
    b
}

fn message(win: &Win, title: &str, text: &str) {
    let body = centered();
    body.append(&hero("dialog-warning-symbolic", "warn", title, text));
    show(win, &page(&body), true);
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
    body.append(&adw::Spinner::builder().width_request(48).height_request(48).build());
    body.append(&label("Sprawdzam plik…", "title-3"));
    let screen = show(win, &body, true);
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

fn big_icon(icon: &str, name: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.append(&gtk::Image::builder().icon_name(icon).pixel_size(80).build());
    b.append(&gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(14).build());
    b
}

/// „Przeciągnij do Aplikacji” albo jeden przycisk.
fn offer(win: &Rc<Win>, kind: Kind, source: String, plan: ops::Plan) {
    let info = plan.description;
    let name = info.as_deref().and_then(|i| i.lines().next()).map_or_else(
        || std::path::Path::new(&source).file_stem().map_or_else(|| source.clone(), |n| n.to_string_lossy().into_owned()),
        str::to_string,
    );
    let body = centered();
    let title = if plan.replaces.is_some() { format!("Zastąpić zainstalowaną wersję {name}?") } else { format!("Zainstalować {name}?") };
    body.append(&label(&title, "title-2"));
    let hint = plan.replaces.as_ref().map_or_else(|| "Przeciągnij ikonę do Aplikacji".to_string(), |old| format!("Obecna ({old}) trafi do kosza."));
    body.append(&label(&hint, "dim-label"));

    let drag = gtk::Box::builder().spacing(18).halign(gtk::Align::Center).margin_top(18).margin_bottom(18).build();
    let app = big_icon("application-x-executable", &name);
    if let (Some(path), Some(image)) = (&plan.icon, app.first_child().and_downcast::<gtk::Image>()) {
        image.set_from_file(Some(path));
    }
    let drag_source = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).build();
    drag_source.connect_prepare(|_, _, _| Some(gdk::ContentProvider::for_value(&"install".to_value())));
    let picture = app.downgrade();
    drag_source.connect_drag_begin(move |s, _| {
        if let Some(widget) = picture.upgrade() {
            s.set_icon(Some(&gtk::WidgetPaintable::new(Some(&widget))), 40, 40);
        }
    });
    app.add_controller(drag_source);
    let folder = big_icon("folder", "Aplikacje");
    folder.add_css_class("am-target");
    drag.append(&app);
    drag.append(&label("⟶", "am-arrow"));
    drag.append(&folder);
    body.append(&drag);

    let button = pill(if plan.replaces.is_some() { "Zastąp" } else { "Zainstaluj" }, "suggested-action");
    body.append(&button);
    if kind == Kind::AppImage {
        let once = pill("Uruchom bez instalowania", "flat");
        body.append(&once);
        let (w, file) = (win.clone(), source.clone());
        once.connect_clicked(move |_| match run_once(&file) {
            Ok(()) => w.window.close(),
            Err(e) => message(&w, "Nie udało się uruchomić", &e.to_string()),
        });
    }
    body.append(&label(plan.warning.as_deref().unwrap_or(warning(kind)), "dim-label"));
    let mut details = kind.label().to_string();
    if let Some(summary) = info.as_deref().and_then(|i| i.lines().nth(1)) {
        details = format!("{summary}\n{details}");
    }
    if kind != Kind::Aur {
        details = format!("{details}\n{source}");
        if let Ok(m) = std::fs::metadata(&source) {
            details = format!("{details}\n{}", glib::format_size(m.len()));
        }
    }
    let text = gtk::Label::builder().label(details).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).xalign(0.0).css_classes(["dim-label"]).build();
    body.append(&gtk::Expander::builder().label("Szczegóły").child(&text).build());
    show(win, &page(&body), true);
    win.window.set_default_widget(Some(&button));
    button.grab_focus();

    let install = {
        let (win, name) = (win.clone(), name.clone());
        Rc::new(move || install(&win, kind, &source, &name))
    };
    let go = install.clone();
    button.connect_clicked(move |_| go());
    let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
    target.connect_drop(move |_, value, _, _| {
        let ours = value.get::<String>().is_ok_and(|v| v == "install");
        if ours {
            // po zakończeniu przeciągania, bo ekran z ikoną zaraz zniknie
            let go = install.clone();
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

fn install(win: &Rc<Win>, kind: Kind, source: &str, name: &str) {
    if win.busy.get() {
        return;
    }
    let fallback = name.to_string();
    run_lpm(win, ops::install(kind, source), move |win, id, name, _| {
        let name = if name.is_empty() { fallback } else { name };
        let record = ops::list().ok().and_then(|l| l.into_iter().find(|r| r.id == id));
        let mut text = format!("{name} jest w Aplikacjach.");
        if let Some(r) = record.as_ref().filter(|r| !r.commands.is_empty()) {
            text = format!("{name} działa w terminalu: {}", r.commands);
        }
        finished_page(win, "Gotowe!", &text, record.and_then(|r| r.desktop));
    });
}

fn finished_page(win: &Rc<Win>, title: &str, text: &str, desktop: Option<String>) {
    let body = centered();
    let card = hero("object-select-symbolic", "", title, text);
    if let Some(id) = desktop.filter(|id| gio_app(id).is_some()) {
        let open = pill("Otwórz", "suggested-action");
        let (w, app) = (win.clone(), id.clone());
        open.connect_clicked(move |_| {
            launch(&app);
            w.window.close();
        });
        card.append(&open);
        if dock::can_pin(&dock::config(), &id) {
            let pin = pill("Dodaj do docka", "flat");
            pin.connect_clicked(move |b| match dock::pin(&dock::config(), &id) {
                Ok(()) => {
                    b.set_label("Dodano do docka");
                    b.set_sensitive(false);
                }
                Err(e) => b.set_label(&format!("Nie udało się: {e}")),
            });
            card.append(&pin);
        }
    }
    body.append(&card);
    show(win, &page(&body), true);
}

type Done = Box<dyn FnOnce(&Rc<Win>, String, String, bool)>;

fn run_lpm(win: &Rc<Win>, argv: Vec<String>, done: impl FnOnce(&Rc<Win>, String, String, bool) + 'static) {
    let done: Done = Box::new(done);
    let progress = TaskView::new();
    let cancel = Cancel::default();
    win.cancel.replace(cancel.clone());
    win.busy.set(true);
    let close = pill("Przerwij", "");
    progress.root.append(&close);
    show(win, &page(&progress.root), false);
    let (c, w) = (cancel.clone(), win.clone());
    // Po błędzie ten sam przycisk wraca do aplikacji.
    close.connect_clicked(move |_| {
        c.cancel();
        w.busy.set(false);
        home(&w);
    });
    let win = win.clone();
    glib::spawn_future_local(async move {
        progress.set_step("Przygotowuję…", 0.0);
        let screen = win.screen.get();
        let rx = spawn(&argv, None, &cancel);
        let (mut result, mut error) = (None, None);
        let (mut title, mut fraction) = (String::new(), 0.0);
        while let Ok(ev) = rx.recv().await {
            match ev {
                Event::Line(l) => match ops::message(&l) {
                    Message::Step { title: t, index, total } => {
                        fraction = index.saturating_sub(1) as f64 / total.max(1) as f64;
                        progress.set_step(&t, fraction);
                        title = t;
                    }
                    Message::Log(l) => progress.log(&l),
                    Message::Done { id, name, kept } => result = Some((id, name, kept)),
                    Message::Failed(e) => {
                        progress.log(&e);
                        error = Some(e);
                    }
                },
                Event::Exit(ok) => {
                    // kod 3: aktualizacja pominęła zepsutą wersję, to nie jest błąd programów
                    if !ok && error.is_none() {
                        error = Some(format!("Nie udało się: {title}"));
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
            progress.set_step(&e, fraction);
            progress.expand();
            finished(&win, &e);
            close.set_label("Wróć do aplikacji");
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
    add("update", |win| run_lpm(win, ops::update(), |win, _, _, _| finished_page(win, "Gotowe!", "Programy są aktualne.", None)));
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
    let entry = gtk::Entry::builder().placeholder_text("Nazwa pakietu").activates_default(true).build();
    let dialog = adw::AlertDialog::new(Some("Pakiet z AUR"), Some("Dla zaawansowanych."));
    dialog.set_extra_child(Some(&entry));
    dialog.add_responses(&[("no", "Anuluj"), ("yes", "Dalej")]);
    dialog.set_default_response(Some("yes"));
    let w = win.clone();
    dialog.connect_response(Some("yes"), move |_, _| {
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

/// Kafelek na siatce: nazwa, po której się szuka, siedzi w nazwie widżetu.
fn tile(icon: &gtk::Image, name: &str) -> gtk::Box {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["am-app"]).build();
    icon.set_pixel_size(52);
    b.append(icon);
    b.append(&gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(10).width_chars(10).build());
    b.set_tooltip_text(Some(name));
    b.set_widget_name(&name.to_lowercase());
    b
}

/// Prawy przycisk (albo przytrzymanie) daje „Odinstaluj”.
fn menu_on(win: &Rc<Win>, tile: &gtk::Box, id: String) {
    let open = {
        let (win, tile) = (win.clone(), tile.downgrade());
        Rc::new(move || {
            let Some(tile) = tile.upgrade() else { return };
            let popover = gtk::Popover::new();
            let remove = gtk::Button::builder().label("Odinstaluj…").css_classes(["flat"]).build();
            popover.set_child(Some(&remove));
            popover.set_parent(&tile);
            popover.connect_closed(|p| {
                let p = p.clone();
                glib::idle_add_local_once(move || p.unparent());
            });
            let (win, id, p) = (win.clone(), id.clone(), popover.downgrade());
            remove.connect_clicked(move |_| {
                if let Some(p) = p.upgrade() {
                    p.popdown();
                }
                uninstall(&win, id.clone());
            });
            popover.popup();
        })
    };
    let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
    let o = open.clone();
    click.connect_pressed(move |_, _, _, _| o());
    tile.add_controller(click);
    let hold = gtk::GestureLongPress::new();
    hold.connect_pressed(move |_, _, _| open());
    tile.add_controller(hold);
}

/// Sprawdza w tle, czym jest wpis z menu, i pyta o odinstalowanie.
fn uninstall(win: &Rc<Win>, id: String) {
    let win = win.clone();
    glib::spawn_future_local(async move {
        match gio::spawn_blocking(move || ops::installed(&id)).await {
            Ok(Some(rec)) => ask_remove(&win, rec),
            _ => {
                let dialog = adw::AlertDialog::new(Some("Tego nie odinstaluję"), Some("To część systemu albo program spoza Amethyst i Flatpaka."));
                dialog.add_response("ok", "OK");
                dialog.present(Some(&win.window));
            }
        }
    });
}

/// Siatka aplikacji. Czyta tylko menu programów, więc jest od razu; `lpm` dopowiada w tle.
fn home(win: &Rc<Win>) {
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(14).margin_end(14).margin_bottom(14).build();
    let search = gtk::SearchEntry::builder().placeholder_text("Szukaj aplikacji").build();
    body.append(&search);

    let grid = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(3).max_children_per_line(6).valign(gtk::Align::Start).activate_on_single_click(true).build();
    body.append(&gtk::ScrolledWindow::builder().child(&grid).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());

    let drop = gtk::Button::builder().css_classes(["crystal-drop", "am-drop", "flat"]).build();
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.append(&label("Upuść tu plik, żeby zainstalować", "heading"));
    text.append(&label("albo kliknij i wybierz", "dim-label"));
    drop.set_child(Some(&text));
    drop.set_action_name(Some("win.open"));
    body.append(&drop);

    let query = search.clone();
    grid.set_filter_func(move |child| child.child().is_some_and(|c| c.widget_name().contains(query.text().trim().to_lowercase().as_str())));
    let g = grid.clone();
    search.connect_search_changed(move |_| g.invalidate_filter());
    grid.connect_child_activated(|_, child| {
        if let Some(tile) = child.child() {
            // kafelek sam pamięta, co ma zrobić
            let _ = tile.activate_action("tile.open", None);
        }
    });

    let screen = show(win, &adw::Clamp::builder().maximum_size(720).child(&body).build(), false);
    let win = win.clone();
    // Najpierw okno na ekranie, potem ikony.
    glib::idle_add_local_once(move || fill(&win, &grid, screen));
}

fn on_open(tile: &gtk::Box, open: impl Fn() + 'static) {
    let group = gio::SimpleActionGroup::new();
    let action = gio::SimpleAction::new("open", None);
    action.connect_activate(move |_, _| open());
    group.add_action(&action);
    tile.insert_action_group("tile", Some(&group));
}

fn fill(win: &Rc<Win>, grid: &gtk::FlowBox, screen: u32) {
    let mut apps: Vec<gio::AppInfo> = gio::AppInfo::all().into_iter().filter(|a| a.should_show() && a.id().is_none_or(|i| !i.starts_with(APP_ID))).collect();
    apps.sort_by_key(|a| a.display_name().to_lowercase());
    let theme = gdk::Display::default().map(|d| gtk::IconTheme::for_display(&d));
    for app in apps {
        let Some(id) = app.id().map(|i| i.to_string()) else { continue };
        let icon = gtk::Image::from_icon_name("application-x-executable");
        // ikona, której nie ma w motywie, zostaje zwykłą ikoną programu, a nie pustą kartką
        if let Some(i) = app.icon().filter(|i| theme.as_ref().is_none_or(|t| t.has_gicon(i))) {
            icon.set_from_gicon(&i);
        }
        let item = tile(&icon, &app.display_name());
        let (w, open) = (win.clone(), id.clone());
        on_open(&item, move || {
            launch(&open);
            w.window.close();
        });
        menu_on(win, &item, id);
        grid.append(&item);
    }
    // Programy bez wpisu w menu (tylko polecenia w terminalu) zna wyłącznie `lpm`.
    let (win, grid) = (win.clone(), grid.clone());
    glib::spawn_future_local(async move {
        let Ok(Ok(records)) = gio::spawn_blocking(ops::list).await else { return };
        if win.screen.get() != screen {
            return;
        }
        for rec in records.into_iter().filter(|r| r.desktop.is_none()) {
            let item = tile(&gtk::Image::from_icon_name("utilities-terminal"), &rec.name);
            let w = win.clone();
            on_open(&item, move || terminal_program(&w, rec.clone()));
            grid.append(&item);
        }
    });
}

fn terminal_program(win: &Rc<Win>, rec: Record) {
    let text = if rec.commands.is_empty() { "Ten program nie ma okna.".to_string() } else { format!("Uruchom go w terminalu: {}", rec.commands) };
    let dialog = adw::AlertDialog::new(Some(&rec.name), Some(&text));
    dialog.add_responses(&[("remove", "Odinstaluj…"), ("ok", "OK")]);
    let w = win.clone();
    dialog.connect_response(Some("remove"), move |_, _| ask_remove(&w, rec.clone()));
    dialog.present(Some(&win.window));
}

fn ask_remove(win: &Rc<Win>, rec: Record) {
    if win.busy.get() {
        return;
    }
    let text = if rec.kind == Kind::Windows { "Otworzy się Bottles: usuń tam program." } else { "Program zostanie usunięty. Jego pliki w katalogu domowym zostaną." };
    let dialog = adw::AlertDialog::new(Some(&format!("Odinstalować {}?", rec.name)), Some(text));
    dialog.add_responses(&[("no", "Anuluj"), ("yes", "Odinstaluj")]);
    dialog.set_response_appearance("yes", adw::ResponseAppearance::Destructive);
    let w = win.clone();
    dialog.connect_response(Some("yes"), move |_, _| {
        let name = rec.name.clone();
        run_lpm(&w, ops::remove(&rec), move |win, _, _, kept| {
            let text = if kept { "Dokończ usuwanie w Bottles.".to_string() } else { format!("{name} został usunięty.") };
            finished_page(win, "Gotowe!", &text, None);
        });
    });
    dialog.present(Some(&win.window));
}
