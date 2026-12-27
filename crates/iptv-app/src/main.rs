//! L'interface : une fenêtre zgx branchée sur le moteur. mpv dessine la vidéo
//! dans cette même fenêtre.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod bridge;
mod clock;
mod downloads;
mod glide;
mod libmpv;
mod media;
mod motion;
mod native;
mod playback;
mod screens;
mod setup;
mod toaster;
mod ui;
mod video;
mod workers;

use app::App;
use iptv_core::{Engine, Theme, http::HttpOptions, vault::Vault};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};
use ui::rgb;
use zgx::{
    compose::prelude::*,
    theme::{self, ThemeKind, Themes},
};
use zgx_desktop::{Application, FontData, Titlebar, WindowOptions};

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/Inter_400Regular.ttf"),
    include_bytes!("../assets/fonts/Inter_500Medium.ttf"),
    include_bytes!("../assets/fonts/Inter_600SemiBold.ttf"),
    include_bytes!("../assets/fonts/InstrumentSerif_400Regular_Italic.ttf"),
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
    #[cfg(windows)]
    native::libraries::only_from_system()?;
    let folder = data_folder().ok_or("Data folder not found")?;
    std::fs::create_dir_all(&folder)?;
    let engine = Engine::open(folder.join("iptv.db"), vault(), HttpOptions::default());
    let engine = engine.map(Arc::new).map_err(app::say);
    // Ahead of the first playback, which reports the error if there is one.
    std::thread::spawn(libmpv::ready);
    let running: Rc<RefCell<Option<(App, native::Moving)>>> = Rc::default();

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
            caption_height: Some(screens::TITLE_BAR.into()),
            frame_autosave: Some("principale".into()),
            ..Default::default()
        })
        .run({
            let running = running.clone();
            move |cx| {
                let (opening, frames) = (Rc::new(native::Opening::in_place()), cx.frames.clone());
                cx.tasks.spawn(with!([opening] async move {
                    // The sleep ends once that frame is drawn.
                    frames.next().await;
                    zgx::timer::sleep(Duration::from_millis(30)).await;
                    opening.show();
                }));
                cx.tasks.spawn(async move {
                    // Shown by then, whatever became of the first frame.
                    zgx::timer::sleep(Duration::from_secs(2)).await;
                    opening.done();
                });
                let themes = cx.ui.theme().clone();
                register_themes(&themes);
                // Ctrl + F opens the app's own search.
                cx.ui.set_find_in_page(false);
                let app = engine.clone().and_then(|engine| {
                    let images = media::Images::new(folder.join("images")).map_err(|error| error.to_string())?;
                    App::new(engine, images, cx)
                });
                match app {
                    Ok(app) => {
                        cx.render(window(&app, themes));
                        // The small window goes with this one.
                        cx.on_closed(with!([app] move || app.end_pip()));
                        let moving = native::Moving::watch(with!([app] move || app.keep_playing()));
                        *running.borrow_mut() = Some((app, moving));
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
                                .child(ui::empty(ui::Icon::Alert, "Unable to open your data", &error)),
                        );
                    }
                }
            }
        })?;
    if let Some((app, _moving)) = running.take() {
        app.finish();
    }
    Ok(())
}

/// The whole window, drawn again when the theme changes.
fn window(app: &App, themes: Rc<Themes>) -> View {
    let app = app.clone();
    switch(with!([app] move || app.settings.with(|settings| settings.theme)), move |theme, _| {
        apply_theme(&themes, theme);
        screens::shell::shell(&app)
    })
    .w_full()
    .h_full()
}

fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::Dark => "iptv-sombre",
        Theme::Light => "iptv-clair",
    }
}

fn apply_theme(themes: &Themes, theme: Theme) {
    ui::use_theme(theme);
    if let Err(error) = themes.set(theme_name(theme)) {
        eprintln!("{error:?}");
    }
}

/// The site's colours for what zgx draws itself: menus, sliders, messages.
/// The dark ones are applied, as on the site, until the settings are read.
fn register_themes(themes: &Themes) {
    for (theme, kind, base) in
        [(Theme::Light, ThemeKind::Light, theme::LIGHT), (Theme::Dark, ThemeKind::Dark, theme::DARK)]
    {
        ui::use_theme(theme);
        themes.register(
            theme::Theme::new(theme_name(theme), kind)
                .extending(base)
                .with(tok::BACKGROUND, rgb(ui::BACKGROUND))
                .with(tok::SURFACE_BASE, rgb(ui::SIDEBAR))
                .with(tok::SURFACE_RAISED, rgb(ui::CARD))
                .with(tok::SURFACE_OVERLAY, rgb(ui::OVERLAY))
                .with(tok::TEXT_PRIMARY, rgb(ui::TEXT))
                .with(tok::TEXT_SECONDARY, rgb(ui::MUTED))
                .with(tok::BUTTON_BG, rgb(ui::CARD))
                .with(tok::INPUT_BG, rgb(ui::CARD))
                .with(tok::BUTTON_HOVER, rgba(0))
                .with(tok::BUTTON_PRESSED, rgba(0))
                .with(tok::BORDER, rgb(ui::BORDER))
                .with(tok::BORDER_SUBTLE, rgb(ui::BORDER))
                .with(tok::ACCENT, rgb(ui::PRIMARY))
                .with(tok::ACCENT_HOVER, rgb(ui::PRIMARY_HOVER))
                .with(tok::ACCENT_TEXT, rgb(ui::ON_PRIMARY))
                .with(tok::DANGER, rgb(ui::DANGER))
                .with(tok::SCROLLBAR_THUMB, ui::fade(ui::SCROLLBAR, 0.5))
                .with(tok::SCROLLBAR_THUMB_ACTIVE, rgb(ui::SCROLLBAR))
                .with(tok::SCROLLBAR_TRACK, ui::fade(ui::SCROLLBAR, 0.2))
                .with(tok::SELECTION, ui::fade(ui::PRIMARY, 0.35))
                .with(tok::FOCUS_RING, ui::fade(ui::PRIMARY, 0.7)),
        );
    }
    apply_theme(themes, Theme::Dark);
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
