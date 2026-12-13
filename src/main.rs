mod app;
mod drag_mac;
mod fs;
mod icons;
mod text_input;
mod theme;
mod tree;
mod watcher;

use gpui::{
    App, Application, Bounds, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions,
    prelude::*, px, size,
};

use crate::app::{CloseWindow, Quit, SiloApp, bind_app_keys};
use crate::fs::resolve_cli_path;
use crate::text_input::bind_text_input_keys;

fn main() {
    // Ignore macOS Finder/Spotlight `-psn_*` launch arguments
    let arg = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("-psn_"));

    let (initial_dir, initial_select) = match arg {
        Some(a) => resolve_cli_path(Some(a)),
        None => {
            // When launched from Spotlight/Dock, cwd is `/` — open Home directory instead
            let cwd = std::env::current_dir().ok();
            if cwd.as_deref() == Some(std::path::Path::new("/")) {
                let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/"));
                (home, None)
            } else {
                resolve_cli_path(None)
            }
        }
    };

    Application::new().run(move |cx: &mut App| {
        bind_text_input_keys(cx);
        bind_app_keys(cx);

        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        cx.set_menus(vec![Menu {
            name: "Silo".into(),
            items: vec![
                MenuItem::action("Close Window", CloseWindow),
                MenuItem::action("Quit Silo", Quit),
            ],
        }]);

        let bounds = Bounds::centered(None, size(px(1100.0), px(720.0)), cx);
        let initial_dir = initial_dir.clone();
        let initial_select = initial_select.clone();

        let _ = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Silo".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| SiloApp::new(initial_dir, initial_select, window, cx))
            },
        );

        cx.activate(true);
    });
}
