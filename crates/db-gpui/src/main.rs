mod actions;
mod app;
mod forms;
mod grid;
mod parameters;

use app::Workbench;
use gpui_kit::*;

fn main() {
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
                        MenuItem::action("Save SQL File…", actions::SaveQuery),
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
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_min_size: Some(size(px(900.), px(640.))),
                ..Default::default()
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
