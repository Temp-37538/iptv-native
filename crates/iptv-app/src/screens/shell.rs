//! The window around the screens: the sidebar, the way back, what plays.
use super::{browse, cards::kind_name, form, home, saved, search, settings, title};
use crate::{
    app::{App, Form, Route},
    ui::*,
    with,
};
use iptv_core::Kind;
use zgx::{
    compose::prelude::*,
    input::{InputEvent, Key, PointerButton},
};

pub const SIDEBAR_WIDTH: f32 = 228.;
/// A screen's margins, left and right.
pub const MARGINS: f32 = 72.;

pub fn shell(app: &App) -> View {
    let keys = with!([app] move |event: &mut zgx::input::EventContext| match &event.event {
        InputEvent::KeyDown { key, modifiers, repeat: false } => {
            let find = matches!(key, Key::Character(c) if modifiers.control && matches!(c.as_str(), "f" | "k"));
            if find {
                app.go(Route::Search);
                event.prevent_default();
            } else if modifiers.alt && *key == Key::ArrowLeft {
                app.back();
                event.prevent_default();
            }
        }
        // The mouse's back button.
        InputEvent::PointerDown { button: PointerButton::Other(3 | 8), .. } => app.back(),
        _ => {}
    });
    overlay()
        .w_full()
        .h_full()
        .bg(rgb(BACKGROUND))
        .text_color(rgb(TEXT))
        .font_family(SANS)
        .text_size(14.)
        .on_event(keys)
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
        .child(top_strip(app))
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

/// Moves the window, under Windows' own buttons.
fn top_strip(app: &App) -> View {
    row().w_full().h(44.).shrink_0().px(24.).items_center().window_drag().child(switch_or_none(
        with!([app] move || app.can_go_back.get()),
        with!([app] move |can, _| {
            can.then(|| {
                icon_button(Icon::ChevronLeft, "Retour")
                    .on_click(with!([app] move || app.back()))
                    .tooltip("Retour (Alt + ←)")
            })
        }),
    ))
}

fn sidebar(app: &App) -> View {
    let link = |symbol: Icon, label: &'static str, route: Route| {
        let current = with!([app, route] move || app.route.with(|now| *now == route));
        plain(label)
            .w_full()
            .h(38.)
            .px(12.)
            .gap(12.)
            .items_center()
            .justify_start()
            .rounded(10.)
            .reactive_style(with!([current] move || match current() {
                true => Styles::new().bg(fade(PRIMARY, 0.14)),
                false => Styles::new(),
            }))
            .hover(|s| s.bg(rgb(RAISED)))
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Inside))
            .child(switch(current, move |on, _| icon(symbol, 17., if on { PRIMARY } else { MUTED })))
            .child(text(label).text_size(14.).font_weight(500))
            .on_click(with!([app] move || app.go(route.clone())))
    };
    let group = |label: &'static str| muted(label, 12.).px(12.).pt(18.).pb(6.);
    column()
        .w(SIDEBAR_WIDTH)
        .h_full()
        .shrink_0()
        .px(12.)
        .pb(12.)
        .gap(2.)
        .items_stretch()
        .bg(rgb(SIDEBAR))
        .child(div().w_full().h(14.).window_drag())
        .child(source_menu(app))
        .child(div().h(10.))
        .child(link(Icon::Home, "Accueil", Route::Home))
        .child(link(Icon::Search, "Recherche", Route::Search))
        .child(group("Parcourir"))
        .child(link(Icon::Tv, kind_name(Kind::Live), Route::Browse(Kind::Live)))
        .child(link(Icon::Movies, kind_name(Kind::Movie), Route::Browse(Kind::Movie)))
        .child(link(Icon::Series, kind_name(Kind::Series), Route::Browse(Kind::Series)))
        .child(group("Ma liste"))
        .child(link(Icon::Heart, "Favoris", Route::Favorites))
        .child(link(Icon::Bookmark, "À regarder plus tard", Route::WatchLater))
        .child(div().flex_grow(1.).w_full().window_drag())
        .child(switch_or_none(with!([app] move || app.syncing.get()), |syncing, _| {
            syncing.map(|(_, part)| {
                row()
                    .p(12.)
                    .gap(10.)
                    .items_center()
                    .rounded(10.)
                    .bg(rgb(CARD))
                    .child(icon(Icon::Refresh, 14., PRIMARY))
                    .child(muted(part, 12.).text_wrap(true).flex_grow(1.).flex_basis(0.))
            })
        }))
        .child(link(Icon::Settings, "Réglages", Route::Settings))
}

/// The source shown, and a menu to take another.
fn source_menu(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let open = cx.state(false);
        let current = with!([app] move || {
            let id = app.source.get();
            app.sources.with(|all| all.iter().find(|source| Some(source.id) == id).map(|source| source.name.clone()))
        });
        let trigger = plain("Changer de source")
            .w_full()
            .h(48.)
            .px(10.)
            .gap(10.)
            .items_center()
            .justify_start()
            .rounded(12.)
            .hover(|s| s.bg(rgb(RAISED)))
            .child(
                row()
                    .size(30., 30.)
                    .rounded(9.)
                    .shrink_0()
                    .bg(rgb(PRIMARY))
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::List, 16., ON_PRIMARY)),
            )
            .child(
                text_signal(move || current().unwrap_or_else(|| "Aucune source".into()))
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .font_weight(600)
                    .truncate(),
            )
            .child(icon(Icon::ChevronDown, 15., MUTED));
        let entries = keyed(
            with!([app] move || {
                let chosen = app.source.get();
                app.sources.with(|all| all.iter().map(|s| (s.id, s.name.clone(), chosen == Some(s.id))).collect())
            }),
            with!([app] move |(id, name, chosen): (i64, String, bool), _| {
                entry(if chosen { Icon::Check } else { Icon::List }, &name, chosen)
                    .on_click(with!([app] move || app.select_source(id)))
            }),
        );
        menu("Sources", open, trigger)
            .w(SIDEBAR_WIDTH + 20.)
            .p(6.)
            .gap(2.)
            .rounded(12.)
            .bg(rgb(0x180f0d))
            .border_1()
            .border_color(rgb(BORDER))
            .child(entries.flex_col().w_full().items_stretch())
            .child(entry(Icon::Plus, "Ajouter une source", false).on_click(with!([app] move || {
                app.form.set(Some(Form::Add));
            })))
    })
}

fn entry(symbol: Icon, label: &str, lit: bool) -> View {
    menu_item(label.to_owned())
        .h(36.)
        .px(10.)
        .gap(10.)
        .items_center()
        .rounded(8.)
        .hover(|s| s.bg(rgb(RAISED)))
        .child(icon(symbol, 15., if lit { PRIMARY } else { MUTED }))
        .child(text(label.to_owned()).truncate().flex_grow(1.).flex_basis(0.))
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
