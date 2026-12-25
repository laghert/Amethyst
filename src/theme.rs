//! Wygląd: ciemne szkło i akcent z CrystalDE, a poza CrystalDE motyw systemu.
//! Wspólne z `CrystalOS/crates/ui/src/theme.rs`.
//! Liczby pochodzą z `crystal-core/src/design.rs` (panel 16,18,23; krawędź 9%; promienie 22/14/10).

use adw::prelude::*;

const LAYOUT: &str = include_str!("style.css");

/// Nieprzezroczysty panel: okno nie zależy od rozmycia kompozytora.
const DARK: &str = "
@define-color window_bg_color #101217;
@define-color view_bg_color #171a21;
@define-color headerbar_bg_color #101217;
@define-color headerbar_backdrop_color #101217;
@define-color sidebar_bg_color #0b0d11;
@define-color card_bg_color rgba(255, 255, 255, 0.05);
@define-color dialog_bg_color #171a21;
@define-color popover_bg_color #1b1f27;
";

#[derive(Debug, Default, PartialEq, Eq)]
struct Shell {
    light: bool,
    accent: Option<String>,
}

fn valid_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse(config: &str) -> Shell {
    let root: toml::Table = config.parse().unwrap_or_default();
    let get = |key: &str| root.get("general")?.get(key)?.as_str();
    let preset = match get("accent").unwrap_or_default() {
        "indigo" => "#5e5ce6",
        "purple" => "#9141ac",
        "emerald" => "#2ec27e",
        "amber" => "#e66100",
        "rose" => "#e01b24",
        "slate" => "#5e6c84",
        _ => "#3584e4",
    };
    Shell {
        light: get("color_scheme") == Some("light"),
        accent: Some(get("custom_accent_hex").filter(|h| valid_hex(h)).unwrap_or(preset).to_string()),
    }
}

fn add_css(display: &gtk::gdk::Display, css: &str) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(css);
    gtk::style_context_add_provider_for_display(display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
}

/// Wołaj po starcie aplikacji.
pub fn install() {
    let Some(display) = gtk::gdk::Display::default() else { return };
    add_css(&display, LAYOUT);
    let in_crystalde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("CrystalDE"));
    if !in_crystalde {
        return;
    }
    let shell = parse(&std::fs::read_to_string(gtk::glib::user_config_dir().join("crystalde/config.toml")).unwrap_or_default());
    adw::StyleManager::default().set_color_scheme(if shell.light { adw::ColorScheme::ForceLight } else { adw::ColorScheme::ForceDark });
    if !shell.light {
        add_css(&display, DARK);
    }
    if let Some(accent) = shell.accent {
        add_css(&display, &format!(":root {{ --accent-bg-color: {accent}; }}"));
    }
}

/// Większość tekstów pochodzi z plików i sieci, a etykiety Adwaita czytają znaczniki.
pub fn escape(text: &str) -> gtk::glib::GString {
    gtk::glib::markup_escape_text(text)
}

/// Nagłówek strony: tytuł i jedno zdanie.
pub fn heading(title: &str, description: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.append(&gtk::Label::builder().label(title).xalign(0.0).wrap(true).css_classes(["crystal-title"]).build());
    if !description.is_empty() {
        b.append(&gtk::Label::builder().label(description).xalign(0.0).wrap(true).css_classes(["dim-label"]).build());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_shell_colors_and_ignores_bad_values() {
        let s = parse("[general]\ncolor_scheme = \"light\"\naccent = \"rose\"\n");
        assert_eq!(s, Shell { light: true, accent: Some("#e01b24".into()) });
        let s = parse("[general]\naccent = \"rose\"\ncustom_accent_hex = \"#12zz56\"\n");
        assert_eq!(s.accent.as_deref(), Some("#e01b24"));
        assert_eq!(parse("nie toml ["), Shell { light: false, accent: Some("#3584e4".into()) });
    }
}
