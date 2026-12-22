//! The sidebar: the source, the parts of the catalogue, the user's lists.
//! It folds to its icons.
use super::{
    header::{HEIGHT, ghost},
    shell::{SIDEBAR_FOLDED, SIDEBAR_WIDTH},
};
use crate::{
    app::{App, Form, Peek, Route},
    ui::{rgb, *},
    with,
};
use iptv_core::{Kind, Source, SourceType};
use std::{cell::Cell, rc::Rc, time::Duration};
use zgx::{
    compose::{Placement, PlacementEdge, PlacementSide, Tooltip, prelude::*},
    reactive::Signal,
    scene::Insets,
    theme::Themes,
};

const MOVE: Duration = Duration::from_millis(200);

/// Follows `target` in a straight line, over 200 ms.
pub(super) fn glide(app: &App, cx: &mut Context, target: impl Fn() -> f32 + 'static) -> Signal<f32> {
    let value = cx.state(target());
    let (tasks, frames, themes) = (cx.tasks(), cx.frames(), Themes::of(&app.runtime));
    let turn = Rc::new(Cell::new(0_u64));
    let effect = app.runtime.effect(with!([value] move || {
        let (from, to) = (value.get_untracked(), target());
        turn.set(turn.get() + 1);
        if from == to {
            return;
        }
        if themes.system_preferences().reduced_motion {
            value.set(to);
            return;
        }
        let (mine, turn, value, frames) = (turn.get(), turn.clone(), value.clone(), frames.clone());
        tasks.spawn(async move {
            let start = frames.next().await.time;
            while turn.get() == mine {
                let elapsed = frames.next().await.time - start;
                let part = (elapsed.as_secs_f32() / MOVE.as_secs_f32()).min(1.);
                if turn.get() == mine {
                    value.set(from + (to - from) * part);
                }
                if part == 1. {
                    break;
                }
            }
        });
    }));
    cx.retain(effect);
    value
}

pub fn sidebar(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        // 0 folded, 1 unfolded.
        let open = glide(&app, cx, with!([app] move || if app.sidebar_folded.get() { 0. } else { 1. }));
        let parts = [
            (Kind::Live, Icon::Tv, "TV", ["Parcourir les chaînes", "Rechercher une chaîne"]),
            (Kind::Movie, Icon::Film, "Films", ["Parcourir les catégories", "Rechercher un film"]),
            (Kind::Series, Icon::Movies, "Séries", ["Parcourir les catégories", "Rechercher une série"]),
        ];
        let browse = group("Parcourir", &open)
            .children(parts.map(|(kind, symbol, label, links)| part(&app, kind, symbol, label, links)));
        let search = link(&app, Icon::Search, "Recherche", Some("Ctrl K"), Route::Search)
            .on_click(with!([app] move || app.search_in(None)));
        let list = |symbol, label, route: Route| {
            let go = with!([app, route] move || app.go(route.clone()));
            hint(&app, link(&app, symbol, label, None, route).on_click(go), label)
        };
        let library = group("Bibliothèque", &open)
            .child(hint(&app, search, "Recherche (Ctrl K)"))
            .child(list(Icon::History, "À regarder plus tard", Route::WatchLater))
            .child(list(Icon::Heart, "Favoris", Route::Favorites));
        column()
            .h_full()
            .shrink_0()
            .overflow_hidden()
            .items_stretch()
            .bg(rgb(SIDEBAR))
            .reactive_style(with!([open] move || {
                Styles::new().w(SIDEBAR_FOLDED + (SIDEBAR_WIDTH - SIDEBAR_FOLDED) * open.get())
            }))
            .child(top(&app))
            .child(
                scroll(cx.state(0.))
                    .scrollbar_style(thin_bar())
                    .w_full()
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .child(column().w_full().gap(8.).items_stretch().child(browse).child(library)),
            )
            .child(progress_of_sync(&app))
            .child(foot(&app))
    })
}

/// The source, and the button that folds the sidebar.
fn top(app: &App) -> View {
    let content = switch(
        with!([app] move || app.sidebar_folded.get()),
        with!([app] move |folded, _| {
            if folded {
                let unfold = plain("Déplier la barre latérale").rounded(8.).child(tile()).on_click(with!([app] move || app.fold_sidebar(false)));
                return hint(&app, unfold, "Déplier (Ctrl B)");
            }
            let fold = ghost(Icon::Panel, "Replier la barre latérale")
                .on_click(with!([app] move || app.fold_sidebar(true)))
                .tooltip("Replier (Ctrl B)");
            row()
                .w_full()
                .gap(4.)
                .items_center()
                .child(column().flex_grow(1.).flex_basis(0.).min_w(0.).items_stretch().child(source_menu(&app)))
                .child(fold)
        }),
    );
    row().w_full().h(HEIGHT).shrink_0().px(8.).items_center().window_drag().child(content.w_full())
}

/// A title over its links. The title goes as the sidebar folds.
fn group(title: &str, open: &Signal<f32>) -> View {
    let title = row()
        .px(8.)
        .items_center()
        .overflow_hidden()
        .reactive_style(with!([open] move || Styles::new().h(32. * open.get()).opacity(open.get())))
        .child(text(title.to_owned()).text_size(12.).font_weight(500).text_color(fade(TEXT, 0.7)));
    // The title is no link: the space between links starts after it.
    column().w_full().p(8.).gap(4.).items_stretch().child(title.mb(-4.))
}

/// What a link looks like, lit when it leads to the page shown.
fn menu_button(label: &str, height: f32) -> View {
    plain(label)
        .w_full()
        .h(height)
        .px(8.)
        .gap(8.)
        .items_center()
        .justify_start()
        .rounded(6.)
        .overflow_hidden()
        .hover(|s| s.bg(rgb(SIDEBAR_ACCENT)).text_color(rgb(ON_SIDEBAR_ACCENT)))
        .focus(|s| s.stroke(2., rgb(PRIMARY), StrokeAlign::Inside))
}

fn lit(on: bool) -> Styles {
    if on { Styles::new().bg(rgb(SIDEBAR_ACCENT)).text_color(rgb(ON_SIDEBAR_ACCENT)) } else { Styles::new() }
}

fn name(label: &str) -> View {
    text(label.to_owned()).truncate().flex_grow(1.).flex_basis(0.).min_w(0.)
}

fn link(app: &App, symbol: Icon, label: &str, shortcut: Option<&str>, route: Route) -> View {
    let current = with!([app] move || app.route.with(|now| *now == route));
    let weight = with!([current] move || lit(current()).font_weight(if current() { 500 } else { 400 }));
    let shortcut = shortcut.map(|keys| {
        text(keys.to_owned()).px(6.).shrink_0().rounded(4.).border_1().text_size(10.4).line_height(15.6).reactive_style(
            move || match current() {
                true => Styles::new().text_color(rgb(ON_SIDEBAR_ACCENT)).border_color(fade(ON_SIDEBAR_ACCENT, 0.4)),
                false => Styles::new().text_color(rgb(MUTED)).border_color(rgb(BORDER)),
            },
        )
    });
    menu_button(label, 32.)
        .reactive_style(weight)
        .child(icon_plain(symbol, 16.))
        .child(name(label))
        .when_some(shortcut, |view, shortcut| view.child(shortcut))
}

/// Names what an icon alone leads to, once the sidebar is folded.
fn hint(app: &App, view: View, label: &str) -> View {
    let placement = Placement { side: PlacementSide::Right, align: PlacementEdge::Center, offset: 4. };
    view.tooltip(Tooltip::from(label).placement(placement)).reactive_style(with!([app] move || {
        if app.sidebar_folded.get() { Styles::new() } else { Styles::new().invisible() }
    }))
}

/// A part of the catalogue: its links unfold under it.
fn part(app: &App, kind: Kind, symbol: Icon, label: &'static str, links: [&'static str; 2]) -> View {
    let app = app.clone();
    component(move |cx| {
        let unfolded = with!([app] move || app.sidebar_parts.with(|parts| parts.contains(&kind)));
        let turn = glide(&app, cx, with!([unfolded] move || if unfolded() { 1. } else { 0. }));
        let chevron = icon_plain(Icon::ChevronRight, 16.)
            .reactive_style(move || Styles::new().rotate(turn.get() * std::f32::consts::FRAC_PI_2));
        let trigger = menu_button(label, 32.)
            .expanded_when(unfolded.clone())
            .child(icon_plain(symbol, 16.))
            .child(name(label))
            .child(chevron)
            .on_click(with!([app, unfolded] move || {
                if app.sidebar_folded.get_untracked() {
                    app.fold_sidebar(false);
                    app.unfold_part(kind, true);
                } else {
                    app.unfold_part(kind, !unfolded());
                }
            }));
        let sub = switch_or_none(
            with!([app] move || unfolded() && !app.sidebar_folded.get()),
            with!([app] move |shown, _| shown.then(|| part_links(&app, kind, links))),
        );
        column()
            .w_full()
            .items_stretch()
            .child(hint(&app, trigger, label))
            .child(sub.flex_col().w_full().items_stretch())
    })
}

fn part_links(app: &App, kind: Kind, [browse, search]: [&str; 2]) -> View {
    let browsing = with!([app] move || {
        app.route.with(|route| match route {
            Route::Browse(shown) | Route::Category { kind: shown, .. } => *shown == kind,
            Route::Title(item) => item.kind == kind,
            Route::Channel { .. } => kind == Kind::Live,
            _ => false,
        })
    });
    let searching = with!([app] move || app.route.get() == Route::Search && app.query_kind.get() == Some(kind));
    let browse = menu_button(browse, 28.)
        .reactive_style(move || lit(browsing()))
        .child(name(browse))
        .on_click(with!([app] move || app.go(Route::Browse(kind))));
    let search = menu_button(search, 28.)
        .reactive_style(move || lit(searching()))
        .child(name(search))
        .on_click(with!([app] move || app.search_in(Some(kind))));
    column()
        .mx(14.)
        .px(10.)
        .py(2.)
        .gap(4.)
        .items_stretch()
        .border_edges(Insets { left: 1., ..Default::default() })
        .border_color(rgb(BORDER))
        .child(browse)
        .child(search)
}

fn progress_of_sync(app: &App) -> View {
    let state = with!([app] move || app.syncing.get().map(|(_, part)| (part, app.sidebar_folded.get())));
    switch_or_none(state, |state, _| {
        let (part, folded) = state?;
        let line = row().w_full().h(32.).px(16.).mb(8.).gap(8.).items_center().shrink_0();
        let line = line.child(icon(Icon::Refresh, 16., PRIMARY));
        Some(if folded { line } else { line.child(name(&part).text_size(12.).text_color(rgb(MUTED))) })
    })
    .w_full()
}

fn foot(app: &App) -> View {
    let current = with!([app] move || app.route.get() == Route::Settings);
    let settings = ghost(Icon::Settings, "Réglages")
        .rounded(16.)
        .reactive_style(move || lit(current()))
        .hover(|s| s.bg(rgb(SIDEBAR_ACCENT)).text_color(rgb(ON_SIDEBAR_ACCENT)))
        .on_click(with!([app] move || app.go(Route::Settings)))
        .tooltip("Réglages");
    row()
        .w_full()
        .h(HEIGHT)
        .shrink_0()
        .gap(8.)
        .items_center()
        .justify_center()
        .border_edges(Insets { top: 2., ..Default::default() })
        .border_color(rgb(BORDER))
        .child(settings)
}

fn source_type(source: &Source) -> &'static str {
    match source.source_type {
        SourceType::Xtream => "Compte Xtream",
        SourceType::M3u => "Playlist M3U",
    }
}

/// A name over a smaller line.
fn two_lines(name: impl Fn() -> String + 'static, about: impl Fn() -> String + 'static) -> View {
    column()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .items_stretch()
        .child(text_signal(name).font_weight(500).line_height(17.5).truncate())
        .child(text_signal(about).text_size(12.).line_height(15.).opacity(0.7).truncate())
}

/// The source shown, and a menu to take another.
fn source_menu(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let open = cx.state(false);
        let current = with!([app] move || {
            let id = app.source.get();
            app.sources.with(|all| all.iter().find(|source| Some(source.id) == id).cloned())
        });
        let title = with!([current] move || current().map_or("Aucune source".into(), |source| source.name));
        let about = move || current().as_ref().map(source_type).unwrap_or_default().to_owned();
        let trigger = menu_button("Changer de source", 48.)
            .reactive_style(with!([open] move || lit(open.get())))
            .child(tile())
            .child(two_lines(title, about))
            .child(icon_plain(Icon::ChevronsUpDown, 16.));
        let entries = keyed(
            with!([app] move || app.sources.with(|all| all.iter().map(|s| (s.id, s.name.clone())).collect())),
            with!([app, open] move |(id, _): (i64, String), _| source_line(&app, id, &open)),
        );
        let add = menu_item("Ajouter une source")
            .p(8.)
            .gap(8.)
            .items_center()
            .rounded(6.)
            .hover(|s| s.bg(rgb(PRIMARY)).text_color(rgb(ON_PRIMARY)))
            .child(icon_plain(Icon::Plus, 16.))
            .child(text("Ajouter une source").font_weight(500))
            .on_click(with!([app] move || { app.form.set(Some(Form::Add)); }));
        menu("Sources", open, trigger)
            .placement(Placement { side: PlacementSide::Right, align: PlacementEdge::Start, offset: 4. })
            .w(320.)
            .p(4.)
            .rounded(8.)
            .bg(rgb(OVERLAY))
            .border_1()
            .border_color(rgb(BORDER))
            .child(muted("Mes sources", 12.).px(8.).py(6.))
            .child(entries.flex_col().w_full().items_stretch())
            .child(div().w_full().h(1.).my(4.).bg(rgb(BORDER)))
            .child(add)
    })
}

/// The mark of the source, in the button around it.
fn tile() -> View {
    row().size(32., 32.).shrink_0().rounded(8.).items_center().justify_center().bg(rgb(PRIMARY)).child(icon(
        Icon::List,
        16.,
        ON_PRIMARY,
    ))
}

fn source_line(app: &App, id: i64, open: &Signal<bool>) -> View {
    let Some(source) = app.sources.with_untracked(|all| all.iter().find(|source| source.id == id).cloned()) else {
        return row();
    };
    let action = |symbol: Icon, label: &str| {
        plain(label)
            .size(36., 32.)
            .shrink_0()
            .rounded(6.)
            .items_center()
            .justify_center()
            .bg(rgb(PRIMARY))
            .text_color(rgb(ON_PRIMARY))
            .hover(|s| s.bg(fade(PRIMARY, 0.8)))
            .child(icon_plain(symbol, 16.))
    };
    let (title, about) = (source.name.clone(), source_type(&source));
    let choose = menu_item(source.name.clone())
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .p(8.)
        .rounded(6.)
        .hover(|s| s.bg(rgb(RAISED)))
        .child(two_lines(move || title.clone(), move || about.to_owned()))
        .on_click(with!([app] move || app.select_source(id)));
    let edit = action(Icon::Pencil, "Modifier").on_click(with!([app, open] move || {
        open.set(false);
        app.form.set(Some(Form::Change(source.clone())));
    }));
    let refresh = action(Icon::Refresh, "Mettre à jour le catalogue").on_click(with!([app, open] move || {
        open.set(false);
        app.sync(id);
    }));
    row().w_full().pr(8.).gap(8.).items_center().child(choose).child(edit).child(refresh)
}
