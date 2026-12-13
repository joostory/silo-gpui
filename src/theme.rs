use gpui::{Hsla, rgb, rgba};

pub struct Theme;

impl Theme {
    // Surfaces (macOS dark Finder/Zed inspired)
    pub fn bg_window() -> Hsla {
        rgb(0x1c1c1e).into()
    }
    pub fn bg_toolbar() -> Hsla {
        rgb(0x262629).into()
    }
    pub fn bg_sidebar() -> Hsla {
        rgb(0x212124).into()
    }
    pub fn bg_content() -> Hsla {
        rgb(0x1a1a1d).into()
    }
    pub fn bg_header() -> Hsla {
        rgb(0x222226).into()
    }
    pub fn bg_input() -> Hsla {
        rgb(0x161618).into()
    }
    pub fn bg_row_alt() -> Hsla {
        rgb(0x1e1e21).into()
    }
    pub fn bg_hover() -> Hsla {
        rgba(0xffffff0f).into()
    }
    pub fn bg_selected_active() -> Hsla {
        rgb(0x0a64d2).into()
    }
    pub fn bg_selected_inactive() -> Hsla {
        rgb(0x34343a).into()
    }
    pub fn bg_button_active() -> Hsla {
        rgba(0x0a84ff33).into()
    }

    // Borders
    pub fn border() -> Hsla {
        rgb(0x323236).into()
    }
    pub fn border_focus() -> Hsla {
        rgb(0x0a84ff).into()
    }

    // Text
    pub fn text_primary() -> Hsla {
        rgb(0xe8e8ec).into()
    }
    pub fn text_secondary() -> Hsla {
        rgb(0x9a9aa2).into()
    }
    pub fn text_muted() -> Hsla {
        rgb(0x6e6e77).into()
    }
    pub fn text_on_accent() -> Hsla {
        rgb(0xffffff).into()
    }

    // Accents
    pub fn accent() -> Hsla {
        rgb(0x0a84ff).into()
    }
    pub fn folder_icon() -> Hsla {
        rgb(0x52a8ff).into()
    }
    pub fn app_badge_bg() -> Hsla {
        rgb(0x5e5ce6).into()
    }
    pub fn danger() -> Hsla {
        rgb(0xff453a).into()
    }
    pub fn success() -> Hsla {
        rgb(0x30d158).into()
    }
    pub fn selection_bg() -> Hsla {
        rgba(0x0a84ff55).into()
    }
}
