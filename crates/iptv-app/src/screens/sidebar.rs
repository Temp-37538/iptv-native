//! The sidebar: the source, the parts of the catalogue, the user's lists.
//! It folds to its icons.
use super::{
    header::{HEIGHT, ghost, ghost_frame},
    shell::{SIDEBAR_FOLDED, SIDEBAR_WIDTH},
};
use crate::{
    app::{App, Load, Peek, Route, Spot},
    clock,
    glide::smooth,
    motion::{Ease, follow, opening},
    ui::{rgb, *},
    with,
};
use iptv_core::{Account, Kind, Source, SourceType, Theme, time::now_ms};
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    time::Duration,
};
use zgx::{
    compose::{Placement, PlacementEdge, PlacementSide, Tooltip, prelude::*},
    reactive::Signal,
    scene::Insets,
};

const MOVE: Duration = Duration::from_millis(200);
/// The two links under a part of the catalogue.
const LINKS_HEIGHT: f32 = 64.;
const LINK_HEIGHT: f32 = 28.;
const LINKS_GAP: f32 = 4.;
const LINKS_PAD: f32 = 2.;
/// Where the line to a link comes down, and where the links start.
const LINE_LEFT: f32 = 1.;
const LINKS_INDENT: f32 = 11.;

/// Follows `target` in a straight line, over 200 ms.
pub(super) fn glide(cx: &mut Context, target: impl Fn() -> f32 + 'static) -> Signal<f32> {
    follow(cx, target(), MOVE, Ease::Linear, target)
}

pub fn sidebar(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        // 0 folded, 1 unfolded.
        let open = glide(cx, with!([app] move || if app.sidebar_folded.get() { 0. } else { 1. }));
        let parts = [
            (Kind::Live, Icon::Tv, "TV", ["Browse channels", "Search channels"]),
            (Kind::Movie, Icon::Film, "Movies", ["Browse categories", "Search movies"]),
            (Kind::Series, Icon::Movies, "Series", ["Browse categories", "Search series"]),
        ];
        let browse = group("Browse", &open)
            .children(parts.map(|(kind, symbol, label, links)| part(&app, &open, kind, symbol, label, links)));
        let search = link(&app, Icon::Search, "Search", Some("Ctrl K"), Route::Search)
            .on_click(with!([app] move || app.search_in(None)));
        let list = |symbol, label, route: Route| {
            let go = with!([app, route] move || app.go(route.clone()));
            hint(&app, link(&app, symbol, label, None, route).on_click(go), label)
        };
        let library = group("Library", &open)
            .child(hint(&app, search, "Search (Ctrl K)"))
            .child(list(Icon::History, "Watch Later", Route::WatchLater))
            .child(list(Icon::Heart, "Favorites", Route::Favorites));
        let width = app.sidebar_width.clone();
        cx.retain(app.runtime.effect(with!([open, width] move || {
            width.set(SIDEBAR_FOLDED + (SIDEBAR_WIDTH - SIDEBAR_FOLDED) * open.get());
        })));
        // As it moves its edge uncovers what it holds, which stays in place.
        let inside = with!([open] move || {
            Styles::new().w(if open.get() > 0. { SIDEBAR_WIDTH } else { SIDEBAR_FOLDED })
        });
        let offset = app.offset(Spot::Sidebar);
        let links = scroll(offset.clone())
            .scrollbar_style(edge_bar())
            .w_full()
            .flex_grow(1.)
            .flex_basis(0.)
            .child(column().w_full().gap(8.).items_stretch().child(browse).child(library));
        let content = column()
            .h_full()
            .shrink_0()
            .items_stretch()
            .reactive_style(inside)
            .child(top(&app, &open))
            .child(smooth(offset, links))
            .child(progress_of_sync(&app))
            .child(foot(&app, &open));
        row()
            .h_full()
            .shrink_0()
            .overflow_hidden()
            .items_stretch()
            .bg(rgb(SIDEBAR))
            .reactive_style(move || Styles::new().w(width.get()))
            .child(content)
    })
}

/// The source, and the button that folds the sidebar.
fn top(app: &App, open: &Signal<f32>) -> View {
    let content = switch(
        with!([open] move || open.get() == 0.),
        with!([app, open] move |folded, _| {
            if folded {
                let unfold = plain("Expand sidebar").rounded(8.).child(tile()).on_click(with!([app] move || app.fold_sidebar(false)));
                return hint(&app, unfold, "Expand (Ctrl B)");
            }
            let fold = ghost(Icon::Panel, "Collapse sidebar")
                .on_click(with!([app] move || app.fold_sidebar(true)))
                .tooltip("Collapse (Ctrl B)");
            row()
                .w_full()
                .gap(4.)
                .items_center()
                // The mark goes where it is once folded.
                .reactive_style(with!([open] move || Styles::new().translate(-8. * (1. - open.get()), 0.)))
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
fn part(
    app: &App,
    open: &Signal<f32>,
    kind: Kind,
    symbol: Icon,
    label: &'static str,
    links: [&'static str; 2],
) -> View {
    let (app, open) = (app.clone(), open.clone());
    component(move |cx| {
        let unfolded = with!([app] move || app.sidebar_parts.with(|parts| parts.contains(&kind)));
        let turn = glide(cx, with!([unfolded] move || if unfolded() { 1. } else { 0. }));
        let chevron =
            icon_plain(Icon::ChevronRight, 16.).reactive_style(move || Styles::new().rotate(turn.get() * FRAC_PI_2));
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
        let height = follow(
            cx,
            if unfolded() { 1. } else { 0. },
            MOVE,
            Ease::Out,
            with!([unfolded] move || if unfolded() { 1. } else { 0. }),
        );
        // Built while some of it is in sight.
        let sub = switch_or_none(
            with!([open, height] move || height.get() > 0. && open.get() > 0.),
            with!([app] move |shown, _| {
                let (height, open) = (height.clone(), open.clone());
                shown.then(|| {
                    column()
                        .w_full()
                        .items_stretch()
                        .overflow_hidden()
                        .reactive_style(move || Styles::new().h(LINKS_HEIGHT * height.get() * open.get()))
                        .child(part_links(&app, kind, links).shrink_0())
                })
            }),
        );
        column()
            .w_full()
            .items_stretch()
            .child(hint(&app, trigger, label))
            .child(sub.flex_col().w_full().items_stretch())
    })
}

/// The links of a part. A single line comes down from its icon and curves into
/// the one that leads to the page shown. Nothing when neither does.
fn part_links(app: &App, kind: Kind, [browse, search]: [&'static str; 2]) -> View {
    let app = app.clone();
    component(move |cx| links_of(&app, kind, [browse, search], cx))
}

fn links_of(app: &App, kind: Kind, [browse, search]: [&'static str; 2], cx: &mut Context) -> View {
    let browsing = with!([app] move || {
        app.route.with(|route| match route {
            Route::Browse(shown) | Route::Category { kind: shown, .. } => *shown == kind,
            Route::Title(item) => item.kind == kind,
            Route::Channel { .. } => kind == Kind::Live,
            _ => false,
        })
    });
    let searching = with!([app] move || app.route.get() == Route::Search && app.query_kind.get() == Some(kind));
    let browse = menu_button(browse, LINK_HEIGHT)
        .reactive_style(with!([browsing] move || lit(browsing())))
        .child(name(browse))
        .on_click(with!([app] move || app.open_tab(kind)));
    let search = menu_button(search, LINK_HEIGHT)
        .reactive_style(with!([searching] move || lit(searching())))
        .child(name(search))
        .on_click(with!([app] move || app.search_in(Some(kind))));
    let place = glide(cx, with!([searching] move || if searching() { LINK_HEIGHT + LINKS_GAP } else { 0. }));
    // The bottom left corner of a larger frame, the rest of it out of sight.
    let frame = div()
        .absolute()
        .left(0.)
        .bottom(0.)
        .size(4. * LINKS_INDENT, 2. * LINKS_HEIGHT)
        .rounded(8.)
        .border(1.)
        .border_color(fade(MUTED, 0.6));
    let line = div().absolute().left(LINE_LEFT).top(0.).w(LINKS_INDENT - LINE_LEFT).overflow_hidden().child(frame);
    let line = line.reactive_style(move || {
        let styles = Styles::new().h(LINKS_PAD + LINK_HEIGHT / 2. + place.get());
        if browsing() || searching() { styles.visible() } else { styles.invisible() }
    });
    column()
        .relative()
        .mx(14.)
        .pl(LINKS_INDENT)
        .pr(10.)
        .py(LINKS_PAD)
        .gap(LINKS_GAP)
        .items_stretch()
        .child(browse)
        .child(search)
        .child(line)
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

/// The refresh, the settings and the theme, side by side, then one over the
/// other as the sidebar folds.
fn foot(app: &App, open: &Signal<f32>) -> View {
    // From its place in the folded sidebar to its place in the whole one.
    let placed = |view: View, folded: (f32, f32), whole: (f32, f32)| {
        div().absolute().child(view).reactive_style(with!([open] move || {
            let part = open.get();
            let middle = (SIDEBAR_FOLDED + (SIDEBAR_WIDTH - SIDEBAR_FOLDED) * part) / 2.;
            Styles::new()
                .left(middle + folded.0 + (whole.0 - folded.0) * part)
                .top(folded.1 + (whole.1 - folded.1) * part)
        }))
    };
    let refresh = round(ghost(Icon::Refresh, "Refresh catalog"))
        .on_click(with!([app] move || {
            if let Some(id) = app.source.get_untracked() {
                app.sync(id);
            }
        }))
        .tooltip("Refresh catalog");
    let current = with!([app] move || app.route.get() == Route::Settings);
    let settings = round(ghost(Icon::Settings, "Settings"))
        .reactive_style(move || lit(current()))
        .on_click(with!([app] move || app.go(Route::Settings)))
        .tooltip("Settings");
    div()
        .relative()
        .w_full()
        .shrink_0()
        .border_edges(Insets { top: 2., ..Default::default() })
        .border_color(rgb(BORDER))
        .reactive_style(with!([open] move || Styles::new().h(144. - (144. - HEIGHT) * open.get())))
        .child(placed(refresh, (-16., 14.), (-56., 14.)))
        .child(placed(settings, (-16., 54.), (-16., 14.)))
        .child(placed(theme_button(app), (-16., 94.), (24., 14.)))
}

fn round(button: View) -> View {
    button.hover(|s| s.bg(rgb(SIDEBAR_ACCENT)).text_color(rgb(ON_SIDEBAR_ACCENT)))
}

/// Goes from one theme to the other: it turns once while the sun and the moon
/// take each other's place.
fn theme_button(app: &App) -> View {
    const TURN: f32 = 300.;
    const DELAY: f32 = 150.;
    let app = app.clone();
    component(move |cx| {
        // The window is drawn again in the new theme: this button is the new one.
        let start = if app.theme_turns.replace(false) { 0. } else { TURN + DELAY };
        let time = follow(cx, start, Duration::from_millis(450), Ease::Linear, || TURN + DELAY);
        let dark = app.settings.with_untracked(|settings| settings.theme == Theme::Dark);
        let (shown, gone) = if dark { (Icon::Moon, Icon::Sun) } else { (Icon::Sun, Icon::Moon) };
        let symbol = |symbol: Icon, comes: bool| {
            icon_plain(symbol, 16.).absolute().left(8.).top(8.).reactive_style(with!([time] move || {
                let since = time.get() - if comes { DELAY } else { 0. };
                let part = Ease::Out.at((since / TURN).clamp(0., 1.));
                let size = if comes { part } else { 1. - part };
                Styles::new().scale(size).opacity(size).rotate((size - 1.) * FRAC_PI_2)
            }))
        };
        let (label, to) = if dark { ("Light theme", Theme::Light) } else { ("Dark theme", Theme::Dark) };
        let whole = with!([time] move || {
            Styles::new().rotate(Ease::Out.at((time.get() / TURN).min(1.)) * TAU)
        });
        ghost_frame(label)
            .child(
                div()
                    .relative()
                    .size(32., 32.)
                    .reactive_style(whole)
                    .child(symbol(gone, false))
                    .child(symbol(shown, true)),
            )
            .on_click(with!([app] move || {
                app.theme_turns.set(true);
                app.change_settings(move |settings| settings.theme = to);
            }))
            .tooltip(label)
    })
}

/// When the account ends, once its provider gave a date, and what it is
/// otherwise.
fn about_source(app: &App, source: &Source) -> String {
    let account = match app.account(source.id) {
        Load::Ready(account) => (*account).clone(),
        _ => None,
    };
    match account.filter(|account| account.expires_at.is_some()) {
        Some(account) => short_subscription(&account),
        None => source_type(source).to_owned(),
    }
}

/// `home::subscription`, for the little room there is in the sidebar.
fn short_subscription(account: &Account) -> String {
    let day = account.expires_at.filter(|at| *at > now_ms() / 1000).and_then(clock::date);
    day.map_or("Expired".into(), |day| format!("Until {day}"))
}

fn source_type(source: &Source) -> &'static str {
    match source.source_type {
        SourceType::Xtream => "Xtream account",
        SourceType::M3u => "M3U playlist",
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
        let title = with!([current] move || current().map_or("No playlist".into(), |source| source.name));
        let effect = app.runtime.effect(with!([app] move || {
            if let Some(id) = app.source.get() {
                app.check_account(id);
            }
        }));
        cx.retain(effect);
        let about = with!([app] move || {
            current().map(|source| about_source(&app, &source)).unwrap_or_default()
        });
        let trigger = menu_button("Switch playlist", 48.)
            .reactive_style(with!([open] move || lit(open.get())))
            .child(tile())
            .child(two_lines(title, about))
            .child(icon_plain(Icon::ChevronsUpDown, 16.));
        let entries = keyed(
            with!([app] move || app.sources.with(|all| all.iter().map(|s| (s.id, s.name.clone())).collect())),
            with!([app, open] move |(id, _): (i64, String), _| source_line(&app, id, &open)),
        );
        let add = entry("Add playlist")
            .p(8.)
            .gap(8.)
            .items_center()
            .rounded(6.)
            .hover(|s| s.bg(rgb(PRIMARY)).text_color(rgb(ON_PRIMARY)))
            .child(icon_plain(Icon::Plus, 16.))
            .child(text("Add playlist").font_weight(500))
            .on_click(with!([app] move || app.go(Route::AddSource(None))));
        let style = opening(cx, &open);
        menu("Playlists", open, trigger)
            .reactive_style(style)
            .placement(Placement { side: PlacementSide::Right, align: PlacementEdge::Start, offset: 4. })
            .w(320.)
            .p(4.)
            .rounded(8.)
            .bg(rgb(OVERLAY))
            .border_1()
            .border_color(rgb(BORDER))
            .child(muted("My Playlists", 12.).px(8.).py(6.))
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
    app.check_account(id);
    let (title, deleted) = (source.name.clone(), source.clone());
    let about = with!([app, source] move || about_source(&app, &source));
    let choose = entry(source.name.clone())
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .p(8.)
        .rounded(6.)
        .hover(|s| s.bg(rgb(RAISED)))
        .child(two_lines(move || title.clone(), about))
        .on_click(with!([app] move || app.select_source(id)));
    let edit = coded_button(Icon::Pencil, "Edit", PRIMARY).on_click(with!([app, open] move || {
        open.set(false);
        app.editing.set(Some(source.clone()));
    }));
    let refresh = coded_button(Icon::Refresh, "Refresh catalog", REFRESH).on_click(with!([app, open] move || {
        open.set(false);
        app.sync(id);
    }));
    let delete = coded_button(Icon::Trash, "Delete", DANGER).on_click(with!([app, open] move || {
        open.set(false);
        app.deleting.set(Some(deleted.clone()));
    }));
    row().w_full().pr(8.).gap(8.).items_center().child(choose).child(edit).child(refresh).child(delete)
}
