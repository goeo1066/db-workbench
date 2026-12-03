#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod actions;
mod app;
mod forms;
mod grid;
mod parameters;
mod sql_file;

use app::Workbench;
use gpui_kit::*;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("DB Workbench {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            println!(
                "DB Workbench {}\n\nUsage: db-workbench [--version | --help]\nRun without arguments to open the desktop client.",
                env!("CARGO_PKG_VERSION")
            );
            return;
        }
        _ => {}
    }
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            cx.set_menus(vec![
                Menu {
                    disabled: false,
                    name: "DB Workbench".into(),
                    items: vec![
                        MenuItem::action("Settings…", actions::ShowSettings),
                        MenuItem::separator(),
                        MenuItem::action("Quit DB Workbench", actions::Quit),
                    ],
                },
                Menu {
                    disabled: false,
                    name: "File".into(),
                    items: vec![
                        MenuItem::action("New SQL Tab", actions::NewQuery),
                        MenuItem::action("Open SQL File…", actions::OpenQuery),
                        MenuItem::action("Save SQL File", actions::SaveQuery),
                        MenuItem::action("Save SQL File As…", actions::SaveQueryAs),
                        MenuItem::action("Close SQL Tab", actions::CloseQuery),
                    ],
                },
                Menu {
                    disabled: false,
                    name: "Query".into(),
                    items: vec![
                        MenuItem::action("Execute", actions::ExecuteQuery),
                        MenuItem::action("Cancel", actions::CancelQuery),
                        MenuItem::separator(),
                        MenuItem::action("Commit", actions::Commit),
                        MenuItem::action("Rollback", actions::Rollback),
                    ],
                },
            ]);
            let bounds = Bounds::centered(None, size(px(1360.), px(900.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("DB Workbench".into()),
                    ..gpui_kit::component::TitleBar::title_bar_options()
                }),
                window_min_size: Some(size(px(900.), px(640.))),
                ..gpui_kit::component::TitleBar::window_options()
            };
            match gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Workbench::new(window, cx))
            }) {
                Ok((_, _)) => cx.activate(true),
                Err(_) => {
                    eprintln!("DB Workbench could not open a desktop window.");
                    cx.quit();
                }
            }
        });
}
