mod app;
mod drag_mac;
mod fs;
mod icons;
mod text_input;
mod theme;
mod tree;
mod watcher;

use gpui::{App, Application, Menu, MenuItem};

use crate::app::{
    CloseWindow, NewFolder, NewWindow, Quit, bind_app_keys, init_shared_state, open_silo_window,
};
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
        init_shared_state(cx);
        bind_text_input_keys(cx);
        bind_app_keys(cx);

        cx.on_action(|_: &Quit, cx| {
            cx.quit();
        });

        cx.on_action(|_: &NewWindow, cx| {
            let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/"));
            open_silo_window(home, None, None, cx);
        });

        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        cx.set_menus(vec![
            Menu {
                name: "Silo".into(),
                items: vec![MenuItem::action("Quit Silo", Quit)],
            },
            Menu {
                name: "File".into(),
                items: vec![
                    MenuItem::action("New Window", NewWindow),
                    MenuItem::action("New Folder", NewFolder),
                    MenuItem::separator(),
                    MenuItem::action("Close Window", CloseWindow),
                ],
            },
        ]);

        open_silo_window(initial_dir.clone(), initial_select.clone(), None, cx);
    });
}
