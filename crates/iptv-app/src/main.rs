//! L'interface : une fenêtre zgx branchée sur le moteur. mpv dessine la vidéo
//! dans cette même fenêtre.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod bridge;
mod clock;
mod media;
mod playback;
mod screens;
mod ui;
mod video;

use app::App;
use iptv_core::{Engine, http::HttpOptions, vault::Vault};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};
use zgx::{
    compose::prelude::*,
    theme::{DARK, Theme, ThemeKind},
};
use zgx_desktop::{Application, FontData, Titlebar, WindowOptions};

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/Inter_400Regular.ttf"),
    include_bytes!("../assets/fonts/Inter_500Medium.ttf"),
    include_bytes!("../assets/fonts/Inter_600SemiBold.ttf"),
    include_bytes!("../assets/fonts/InstrumentSerif_400Regular.ttf"),
];

fn main() {
    // No console on Windows: an error at start is written next to the data.
    if let Err(error) = run() {
        eprintln!("{error}");
        if let Some(folder) = data_folder() {
            let _ = std::fs::write(folder.join("erreur.txt"), error.to_string());
        }
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let folder = data_folder().ok_or("Dossier de données introuvable")?;
    std::fs::create_dir_all(&folder)?;
    let engine = Engine::open(folder.join("iptv.db"), vault(), HttpOptions::default());
    let engine = engine.map(Arc::new).map_err(app::say);
    let running: Rc<RefCell<Option<App>>> = Rc::default();

    let mut application = Application::new().application_id("fr.temp37538.iptv-native")?;
    for font in FONTS {
        application = application.font(FontData::new(Arc::<[u8]>::from(font))?);
    }
    application
        .window(WindowOptions {
            title: "IPTV".into(),
            width: 1280.,
            height: 820.,
            min_size: Some((940., 600.)),
            titlebar: Titlebar::Inset,
            frame_autosave: Some("principale".into()),
            ..Default::default()
        })
        .run({
            let running = running.clone();
            move |cx| {
                theme(cx.ui.theme());
                // Ctrl + F opens the app's own search.
                cx.ui.set_find_in_page(false);
                let app = engine.clone().and_then(|engine| {
                    let images = media::Images::new(folder.join("images")).map_err(|error| error.to_string())?;
                    App::new(
                        engine,
                        images,
                        cx.ui.runtime.clone(),
                        cx.tasks.clone(),
                        cx.viewport.clone(),
                        cx.window_info.controls.clone(),
                        cx.window.clone(),
                    )
                });
                match app {
                    Ok(app) => {
                        cx.render(screens::shell::shell(&app));
                        *running.borrow_mut() = Some(app);
                    }
                    Err(error) => {
                        cx.render(
                            column()
                                .w_full()
                                .h_full()
                                .bg(rgb(ui::BACKGROUND))
                                .text_color(rgb(ui::TEXT))
                                .font_family(ui::SANS)
                                .justify_center()
                                .child(ui::empty(ui::Icon::Alert, "Impossible d'ouvrir vos données", &error)),
                        );
                    }
                }
            }
        })?;
    if let Some(app) = running.take() {
        app.finish();
    }
    Ok(())
}

/// The site's colours for what zgx draws itself: menus, sliders, messages.
fn theme(themes: &zgx::theme::Themes) {
    let theme = Theme::new("iptv", ThemeKind::Dark)
        .extending(DARK)
        .with(tok::BACKGROUND, rgb(ui::BACKGROUND))
        .with(tok::SURFACE_BASE, rgb(ui::SIDEBAR))
        .with(tok::SURFACE_RAISED, rgb(ui::CARD))
        .with(tok::SURFACE_OVERLAY, rgb(0x180f0d))
        .with(tok::TEXT_PRIMARY, rgb(ui::TEXT))
        .with(tok::TEXT_SECONDARY, rgb(ui::MUTED))
        .with(tok::BUTTON_HOVER, rgba(0))
        .with(tok::BUTTON_PRESSED, rgba(0))
        .with(tok::BORDER, rgb(ui::BORDER))
        .with(tok::BORDER_SUBTLE, rgb(ui::BORDER))
        .with(tok::ACCENT, rgb(ui::PRIMARY))
        .with(tok::ACCENT_HOVER, rgb(0xffa471))
        .with(tok::ACCENT_TEXT, rgb(ui::ON_PRIMARY))
        .with(tok::DANGER, rgb(ui::DANGER))
        .with(tok::SELECTION, ui::fade(ui::PRIMARY, 0.35))
        .with(tok::FOCUS_RING, ui::fade(ui::PRIMARY, 0.7));
    themes.register(theme);
    if let Err(error) = themes.set("iptv") {
        eprintln!("{error:?}");
    }
}

fn data_folder() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("IPTV_DOSSIER") {
        return Some(folder.into());
    }
    if cfg!(windows) {
        return Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("iptv-native"));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share/iptv-native"))
}

#[cfg(windows)]
fn vault() -> Arc<dyn Vault> {
    Arc::new(iptv_core::vault::SystemVault::new("iptv-native"))
}

/// Only Windows is supported for now: elsewhere the accounts are forgotten
/// when the program ends.
#[cfg(not(windows))]
fn vault() -> Arc<dyn Vault> {
    Arc::new(iptv_core::vault::MemoryVault::default())
}
