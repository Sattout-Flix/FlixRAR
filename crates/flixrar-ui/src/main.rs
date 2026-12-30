//! FlixRAR's window, drawn by flixui: no graphics card driver is loaded into the program.
#![windows_subsystem = "windows"]
// Setup is this program with another window: most of it stands unused there.
#![cfg_attr(feature = "setup", allow(dead_code))]

mod arabic;
#[allow(dead_code)]
mod context_menu;
mod dialogs;
mod drag_out;
mod watch;
mod email;
#[allow(dead_code)]
mod file_types;
mod i18n;
mod notes;
#[allow(dead_code)]
mod updater;

mod browse;
mod launch;
mod rows;
mod settings;
#[allow(dead_code)]
mod shortcuts;
#[cfg(feature = "setup")]
mod setup;
mod state;
mod taskbar;
mod view;
mod work;

use flixui::host::{self, Page};
use flixui::scene::Scene;
use i18n::Language;
use std::rc::Rc;

/// The small window of the Explorer menus.
const SMALL: (u32, u32) = (540, 300);

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let lang = settings::text("language").and_then(|c| Language::from_code(&c)).unwrap_or_else(Language::detect);
    // Setup has the menus put in Explorer, and taken out again.
    let told = args.first().and_then(|a| a.to_str()).unwrap_or_default();
    if matches!(told, "--register" | "--associate" | "--unregister") {
        let failed = !cfg!(feature = "demo")
            && match told {
                "--register" => context_menu::set_enabled(true, lang, None).is_err(),
                "--associate" => file_types::set(true).is_err(),
                _ => {
                    let _ = file_types::set(false);
                    context_menu::set_enabled(false, lang, None).is_err()
                }
            };
        std::process::exit(failed.into());
    }
    #[cfg(feature = "setup")]
    return setup::run(lang, scene());
    #[cfg(not(feature = "setup"))]
    open(&args, lang);
}

fn scene() -> Scene {
    let fonts: [(&str, &[u8]); 1] = [("Brand", include_bytes!("../../../assets/fonts/Archivo-ItalicBlack.ttf"))];
    Scene::new(include_str!("sheet.css"), &fonts, |src| match src {
        "logo" => Some(include_bytes!("../../../assets/128x128.png").to_vec()),
        "flix" => Some(include_bytes!("../../../assets/flix.png").to_vec()),
        _ => None,
    })
}

fn open(args: &[std::ffi::OsString], lang: Language) {
    let Some(launch) = launch::parse(args, lang) else { return };
    std::thread::spawn(|| work::clean_temp(false));
    let quick = launch.quick();
    if quick {
        host::open_small(SMALL.0, SMALL.1);
        host::open_late();
    }
    let app = state::App::start(launch, lang);
    let dirty = app.dirty.clone();
    let (render, dark, key, back) = (app.clone(), app.clone(), app.clone(), app.clone());
    host::run(
        "FlixRAR",
        Page {
            scene: scene(),
            render: Rc::new(move || view::page(&render)),
            size: Rc::new(|| 100),
            dark: Rc::new(move || dark.st.borrow().dark()),
            opened: if quick { SMALL } else { (1080, 680) },
            sized: Rc::new(|_, _| {}),
            dirty,
            animate: Rc::new(|_, _, _| false),
            // The user may come back from the page of Windows that picks programs, or from
            // installing WinRAR.
            focused: Rc::new(move || {
                back.look_at_files();
                back.look_for_rar();
            }),
            key: Rc::new(move |code, ctrl| key.key(code, ctrl)),
        },
    );
    app.end();
}
