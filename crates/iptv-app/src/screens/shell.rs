//! The window around the screens: what it holds, its keys, what plays.
use super::{browse, form, header::header, home, saved, search, settings, sidebar::sidebar, title};
use crate::{
    app::{App, Form, Peek, Route},
    ui::*,
    with,
};
use iptv_core::Kind;
use zgx::{
    compose::prelude::*,
    input::{InputEvent, Key, PointerButton},
};

pub const SIDEBAR_WIDTH: f32 = 256.;
/// Folded to its icons.
pub const SIDEBAR_FOLDED: f32 = 48.;
/// A screen's margins, left and right.
pub const MARGINS: f32 = 80.;

/// The room right of the sidebar.
pub fn main_width(app: &App) -> f32 {
    let sidebar = if app.sidebar_folded.get() { SIDEBAR_FOLDED } else { SIDEBAR_WIDTH };
    app.viewport.get().0 - sidebar
}

pub fn shell(app: &App) -> View {
    // Heard by the document: a key counts even with nothing focused.
    let keys = with!([app] move |event: &InputEvent| {
        if app.form.with_untracked(Option::is_some) {
            return;
        }
        match event {
            InputEvent::KeyDown { key: Key::Character(letter), modifiers, repeat: false } if modifiers.control => {
                match letter.as_str() {
                    "f" | "k" => app.go(Route::Search),
                    "b" => app.fold_sidebar(!app.sidebar_folded.get_untracked()),
                    _ => {}
                }
            }
            InputEvent::KeyDown { key: Key::ArrowLeft, modifiers, repeat: false } if modifiers.alt => app.back(),
            // The mouse's back button.
            InputEvent::PointerDown { button: PointerButton::Other(3 | 8), .. } => app.back(),
            _ => {}
        }
    });
    overlay()
        .w_full()
        .h_full()
        .bg(rgb(BACKGROUND))
        .text_color(rgb(TEXT))
        .font_family(SANS)
        .text_size(14.)
        .on_document_event(keys)
        .child(
            switch(
                with!([app] move || app.sources.with(Vec::is_empty)),
                with!([app] move |none, _| if none { welcome(&app) } else { inside(&app) }),
            )
            .w_full()
            .h_full(),
        )
        .child(form::modal_form(app))
        .child(zgx_components::toast_host())
}

fn inside(app: &App) -> View {
    let main = column()
        .h_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .child(header(app))
        .child(
            switch(
                with!([app] move || app.route.get()),
                with!([app] move |route, cx| match route {
                    Route::Home => home::screen(&app, cx),
                    Route::Browse(kind) => browse::screen(&app, kind, cx),
                    Route::Category { kind, id, name } => browse::category(&app, kind, id, name, cx),
                    Route::Title(item) => title::screen(&app, item, cx),
                    Route::Search => search::screen(&app, cx),
                    Route::Favorites => saved::screen(&app, true, cx),
                    Route::WatchLater => saved::screen(&app, false, cx),
                    Route::Settings => settings::screen(&app, cx),
                }),
            )
            .flex_col()
            .items_stretch()
            .w_full()
            .flex_grow(1.)
            .flex_basis(0.),
        )
        .child(now_playing(app));
    row().w_full().h_full().items_stretch().child(sidebar(app)).child(main)
}

fn now_playing(app: &App) -> View {
    switch_or_none(
        with!([app] move || app.playing.get()),
        with!([app] move |playing, _| {
            let playing = playing?;
            Some(
                row()
                    .w_full()
                    .h(64.)
                    .shrink_0()
                    .px(24.)
                    .gap(14.)
                    .items_center()
                    .bg(rgb(CARD))
                    .border_edges(zgx::scene::Insets { top: 1., ..Default::default() })
                    .border_color(rgb(BORDER))
                    .child(icon_filled(Icon::Play, 16., PRIMARY))
                    .child(
                        column()
                            .flex_grow(1.)
                            .flex_basis(0.)
                            .gap(2.)
                            .child(text(playing.name).w_full().font_weight(500).truncate())
                            .child(muted(playing.state, 12.)),
                    )
                    .child(secondary(Some(Icon::X), "Arrêter").h(36.).on_click(with!([app] move || app.stop()))),
            )
        }),
    )
    .w_full()
}

/// Nothing yet: the first source to add.
fn welcome(app: &App) -> View {
    column().w_full().h_full().child(div().w_full().h(44.).window_drag()).child(
        column()
            .w_full()
            .flex_grow(1.)
            .items_center()
            .justify_center()
            .pb(60.)
            .gap(18.)
            .child(
                row()
                    .size(72., 72.)
                    .rounded(22.)
                    .bg(rgb(PRIMARY))
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::Tv, 34., ON_PRIMARY)),
            )
            .child(serif("Bienvenue", 52.).heading(1))
            .child(
                muted("Ajoutez votre abonnement pour retrouver vos chaînes, vos films et vos séries. Tout reste sur ce PC.", 15.)
                    .text_wrap(true)
                    .text_align(TextAlign::Center)
                    .max_w(440.)
                    .line_height(23.),
            )
            .child(primary(Some(Icon::Plus), "Ajouter une source").mt(8.).on_click(with!([app] move || {
                app.form.set(Some(Form::Add));
            }))),
    )
}
