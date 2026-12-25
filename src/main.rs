//! Dyskovery shows what fills a disk as a 3D pie you can fly into.

mod app;
mod pie;
mod scan;
mod theme;

use std::{borrow::Cow, path::PathBuf};

use app::{Back, Dyskovery, Enter, Next, OpenFolder, Previous, Quit, Rescan, Reveal};
use gpui::{
    App, AssetSource, Bounds, Focusable, KeyBinding, Menu, MenuItem, SharedString, TitlebarOptions,
    WindowBounds, WindowDecorations, WindowOptions, point, prelude::*, px, size,
};

const FONT: &str = "Inter";

/// The icons, built into the program and found by name.
struct Icons;

macro_rules! icons {
    ($($name:literal),+ $(,)?) => {
        impl AssetSource for Icons {
            fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
                Ok(match path {
                    $($name => Some(Cow::Borrowed(
                        include_bytes!(concat!("../assets/icons/", $name, ".svg")),
                    )),)+
                    _ => None,
                })
            }

            fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
                Ok(vec![$($name.into()),+])
            }
        }
    };
}
icons!(
    "arrow-left",
    "chevron-right",
    "file",
    "files",
    "folder",
    "folder-open",
    "hard-drive",
    "house",
    "lock",
    "minus",
    "refresh-cw",
    "square",
    "x",
);

fn main() {
    // `dyskovery <folder>` scans it right away.
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    let folder = folder.map(|folder| std::path::absolute(&folder).unwrap_or(folder));

    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx: &mut App| {
            let fonts = [
                &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..],
                include_bytes!("../assets/fonts/Inter-Medium.ttf"),
                include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
            ];
            if let Err(error) = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).into()) {
                eprintln!("dyskovery: using a system font: {error}");
            }

            let command = |mac, linux| {
                if cfg!(target_os = "macos") {
                    mac
                } else {
                    linux
                }
            };
            cx.bind_keys([
                KeyBinding::new("escape", Back, None),
                KeyBinding::new("backspace", Back, None),
                KeyBinding::new("left", Back, None),
                KeyBinding::new("enter", Enter, None),
                KeyBinding::new("right", Enter, None),
                KeyBinding::new("down", Next, None),
                KeyBinding::new("up", Previous, None),
                KeyBinding::new(command("cmd-r", "ctrl-r"), Rescan, None),
                KeyBinding::new(command("cmd-o", "ctrl-o"), OpenFolder, None),
                KeyBinding::new(command("cmd-e", "ctrl-e"), Reveal, None),
                KeyBinding::new(command("cmd-q", "ctrl-q"), Quit, None),
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.set_menus([
                Menu::new("Dyskovery").items([MenuItem::action("Quit Dyskovery", Quit)]),
                Menu::new("File").items([
                    MenuItem::action("Choose Folder…", OpenFolder),
                    MenuItem::action("Rescan", Rescan),
                    MenuItem::action("Show in File Manager", Reveal),
                ]),
            ]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1180.0), px(780.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(820.0), px(540.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Dyskovery".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(16.0), px(16.0))),
                }),
                app_id: Some("dyskovery".into()),
                window_decorations: Some(WindowDecorations::Client),
                ..Default::default()
            };
            let window = cx.open_window(options, |window, cx| {
                let view = cx.new(|cx| Dyskovery::new(folder, window, cx));
                view.focus_handle(cx).focus(window, cx);
                view
            });
            cx.spawn(async move |_| {
                if let Err(error) = window.await {
                    eprintln!("dyskovery: can't open a window: {error}");
                    std::process::exit(1);
                }
            })
            .detach();
            cx.activate(true);
        });
}
