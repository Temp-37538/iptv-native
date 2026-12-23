//! The home page: what was started, and the sources.
use super::{
    cards::{ZOOM, channel_tile, content_width, growing_poster, kind_name, placeholder, poster},
    parts::*,
};
use crate::{
    app::{App, Load, Route},
    motion::{Ease, on_hover, opening, watch_pointer, while_on},
    ui::{rgb, *},
    with,
};
use iptv_core::{Continue, Engine, Error, Item, Kind, SourceType, Target, playback, time::now_ms};
use std::rc::Rc;
use zgx::{canvas::GradientStop, compose::prelude::*, reactive::Signal, theme::mix};

const CARD_GAP: f32 = 16.;

pub fn screen(app: &App) -> View {
    switch(
        with!([app] move || app.sources.with(Vec::is_empty)),
        with!([app] move |none, cx| if none { welcome(&app, cx) } else { library(&app, cx) }),
    )
    .flex_col()
    .items_stretch()
    .w_full()
    .h_full()
}

/// Nothing yet: the first source to add.
fn welcome(app: &App, cx: &mut Context) -> View {
    let about = "Add an Xtream or M3U playlist to start watching live TV, movies and series. You can add more later.";
    let content = column()
        .max_w(576.)
        .pt(24.)
        .items_start()
        .child(page_title("Welcome"))
        .child(muted(about, 16.).pt(12.).line_height(28.).text_wrap(true))
        .child(
            primary(Some(Icon::Plus), "Add playlist")
                .mt(24.)
                .on_click(with!([app] move || app.go(Route::AddSource(None)))),
        );
    page(cx.state(0.), content)
}

fn library(app: &App, cx: &mut Context) -> View {
    let quick = |symbol: Icon, label: &'static str, route: Route| {
        secondary_on(Some(symbol), label, rgb(BACKGROUND), rgb(RAISED))
            .border_color(fade(BORDER, 0.8))
            .on_click(with!([app] move || app.go(route.clone())))
    };
    let continued = Row::new(app, cx, |engine| engine.continue_watching(ROW));
    let channels = Row::new(app, cx, |engine| engine.recent_channels(ROW));
    let favorites = Row::new(app, cx, |engine| {
        let listed = engine.favorites()?.into_iter().filter(|entry| entry.available);
        Ok(listed.map(|entry| entry.item).take(ROW).collect())
    });
    let films = Row::new(app, cx, |engine| engine.recently_added(Kind::Movie, ROW));
    let series = Row::new(app, cx, |engine| engine.recently_added(Kind::Series, ROW));
    let nothing_started = continued.list.clone();
    let about = move || match nothing_started.with(Vec::is_empty) {
        false => "Pick up where you left off, or open one of your playlists.",
        true => "Open one of your playlists to start watching.",
    };
    let content = column()
        .items_stretch()
        .child(
            column()
                .pb(40.)
                .child(page_title("Welcome back"))
                .child(text_signal(move || about().to_owned()).text_size(16.).text_color(rgb(MUTED)).pt(8.))
                .child(
                    row()
                        .pt(20.)
                        .gap(8.)
                        .flex_wrap()
                        .child(quick(Icon::Search, "Search", Route::Search))
                        .child(quick(Icon::Heart, "Favorites", Route::Favorites))
                        .child(quick(Icon::Clock, "Watch Later", Route::WatchLater)),
                ),
        )
        .child(continued.show(app, "Continue watching", POSTER_MIDDLE, card))
        .child(channels.show(app, "Recent channels", LOGO_MIDDLE, |app, item, width| {
            channel_tile(app, &Rc::new(item.clone()), width)
        }))
        .child(favorites.show(app, "Favorites", POSTER_MIDDLE, title_card))
        .child(films.show(app, "Recently added movies", POSTER_MIDDLE, title_card))
        .child(series.show(app, "Recently added series", POSTER_MIDDLE, title_card))
        .child(playlists(app));
    page(cx.state(0.), content)
}

/// Posters are a little narrower in a narrow window.
fn card_width(app: &App) -> f32 {
    if app.viewport.get().0 >= 1024. { 176. } else { 160. }
}

fn title_card(app: &App, item: &Item, width: f32) -> View {
    poster(app, &Rc::new(item.clone()), width, true)
}

/// How many titles a row holds at most.
const ROW: usize = 20;
/// The middle of the pictures of a row, in parts of their width.
const POSTER_MIDDLE: f32 = 0.75;
const LOGO_MIDDLE: f32 = 9. / 32.;

/// Titles side by side, and how far they are scrolled.
struct Row<T: 'static> {
    list: Signal<Vec<T>>,
    offset: Signal<f32>,
}

impl<T: Clone + PartialEq + Send + Sync + 'static> Row<T> {
    fn new(app: &App, cx: &mut Context, read: fn(&Engine) -> Result<Vec<T>, Error>) -> Self {
        let answer = app.watch(
            cx,
            with!([app] move || {
                app.version.get();
                read
            }),
        );
        // Drawn again only when a change concerns it.
        let list = cx.state(Vec::new());
        let effect = app.runtime.effect(with!([list] move || {
            if let Load::Ready(answer) = answer.get() {
                list.set(answer.to_vec());
            }
        }));
        cx.retain(effect);
        Self { list, offset: cx.state(0.) }
    }

    /// Nothing at all while it is empty.
    fn show(self, app: &App, title: &'static str, middle: f32, card: fn(&App, &T, f32) -> View) -> View {
        let Self { list, offset } = self;
        switch_or_none(
            move || list.get(),
            with!([app] move |list: Vec<T>, _| {
                (!list.is_empty()).then(|| rail(&app, title, list, offset.clone(), middle, card).pb(40.))
            }),
        )
        .w_full()
        .items_stretch()
    }
}

fn rail<T: 'static>(
    app: &App,
    title: &str,
    list: Vec<T>,
    offset: Signal<f32>,
    middle: f32,
    card: fn(&App, &T, f32) -> View,
) -> View {
    let count = list.len() as f32;
    let shown = with!([app] move || content_width(&app));
    let last = with!([app, shown] move || {
        (count * (card_width(&app) + CARD_GAP) - CARD_GAP - shown()).max(0.)
    });
    let arrow = |forward: bool| {
        let (symbol, label) =
            if forward { (Icon::ChevronRight, "Scroll right") } else { (Icon::ChevronLeft, "Scroll left") };
        let useful = with!([offset, last] move || match forward {
            true => offset.get() < last() - 4.,
            false => offset.get() > 4.,
        });
        let step = with!([offset, last, shown] move || {
            let by = shown() * if forward { 0.85 } else { -0.85 };
            let end = last();
            offset.update(|at| *at = (*at + by).clamp(0., end));
        });
        let side = with!([app] move || {
            // In the middle of the pictures, not of the names under them.
            let place = Styles::new().absolute().top(card_width(&app) * middle - 18.);
            if forward { place.right(4.) } else { place.left(4.) }
        });
        switch_or_none(useful, move |useful, _| {
            useful.then(|| {
                icon_button_on(symbol, label, fade(BACKGROUND, 0.9))
                    .size(36., 36.)
                    .rounded(8.)
                    .border_1()
                    .border_color(rgb(BORDER))
                    .reactive_style(side.clone())
                    .on_click(step.clone())
            })
        })
    };
    let (previous, next) = (arrow(false), arrow(true));
    let cards = switch(
        with!([app] move || card_width(&app)),
        with!([app] move |width, _| {
            row().gap(CARD_GAP).items_start().children(list.iter().map(|entry| card(&app, entry, width)).collect::<Vec<_>>())
        }),
    );
    column()
        .gap(16.)
        .items_stretch()
        .child(section_title(title))
        .child(div().relative().w_full().child(scroll_x(offset).w_full().child(cards)).child(previous).child(next))
}

fn card(app: &App, entry: &Continue, width: f32) -> View {
    let height = width * 1.5;
    let item = Rc::new(Item {
        source_id: entry.source_id,
        kind: entry.kind,
        id: entry.id.clone(),
        name: entry.name.clone(),
        image: entry.image.clone(),
        number: None,
        added: None,
        rating: None,
        archive_days: 0,
    });
    let label = entry.episode.as_ref().map(|(_, label)| label.clone());
    let (target, name) = match &entry.episode {
        Some((id, label)) => {
            (Target::Episode { series_id: entry.id.clone(), id: id.clone() }, format!("{} {label}", entry.name))
        }
        None => (Target::Movie { id: entry.id.clone() }, entry.name.clone()),
    };
    let left = match (entry.position, entry.duration) {
        (0, _) => Some("Next episode".to_owned()),
        (position, length) if length > position => Some(format!("{} left", duration(length - position))),
        _ => None,
    };
    // Only worth saying when there are several.
    let source = app.sources.with_untracked(|all| {
        let source = all.iter().find(|source| source.id == entry.source_id);
        source.filter(|_| all.len() > 1).map(|source| source.name.clone())
    });
    let kind = label.unwrap_or_else(|| "Movie".into());
    let line = [Some(kind), left, source].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let play = with!([app, item] move || app.play(item.source_id, &name, target.clone()));
    let forget = with!([app, item] move || {
        let (source_id, kind, id) = crate::app::key(&item);
        app.act_undoable(
            move |engine| engine.forget_progress(source_id, kind, &id),
            format!("Removed {} from Continue watching", item.name),
            App::progress_changed,
        );
    });
    let ratio = if entry.duration > 0 { entry.position as f32 / entry.duration as f32 } else { 0. };
    component(with!([app] move |cx| {
        let over = cx.state(false);
        let zoom = while_on(cx, ZOOM, Ease::Out, &over);
        let shade = [
            GradientStop { offset: 0., color: rgba(0) },
            GradientStop { offset: 1., color: rgba(0x0000_00b3) },
        ];
        let play_mark = switch_or_none(with!([over] move || over.get()), |over, _| {
            over.then(|| {
                row()
                    .size(48., 48.)
                    .rounded(24.)
                    .items_center()
                    .justify_center()
                    .bg(fade(BACKGROUND, 0.9))
                    .child(icon_filled(Icon::Play, 20., TEXT))
            })
        });
        let poster = div()
            .relative()
            .size(width, height)
            .rounded(12.)
            .overflow_hidden()
            .border_1()
            .border_color(fade(BORDER, 0.5))
            .child(growing_poster(&app, &item, (width - 2., height - 2.), placeholder(Icon::Play, 32.), zoom))
            .child(
                div()
                    .absolute()
                    .left(0.)
                    .bottom(0.)
                    .w(width - 2.)
                    .h((height / 3.).round())
                    .bg_gradient(std::f32::consts::FRAC_PI_2, shade),
            )
            .child(
                plain(format!("Play {}", item.name))
                    .absolute()
                    .left(0.)
                    .top(0.)
                    .size(width - 2., height - 2.)
                    .items_center()
                    .justify_center()
                    .child(play_mark)
                    .on_click(play),
            )
            .child(row().absolute().left(8.).bottom(8.).child(bar(ratio, width - 18.)))
            .child(switch_or_none(with!([over] move || over.get()), move |over, _| {
                over.then(|| {
                    icon_button_on(Icon::X, "Remove from Continue watching", fade(BACKGROUND, 0.85))
                        .absolute()
                        .top(8.)
                        .right(8.)
                        .size(32., 32.)
                        .on_click(forget.clone())
                })
            }));
        column()
            .w(width)
            .shrink_0()
            .gap(8.)
            .on_event(watch_pointer(over))
            .child(poster)
            .child(
                column()
                    .w_full()
                    .gap(2.)
                    .cursor(Cursor::Pointer)
                    .child(
                        text(item.name.clone())
                            .w_full()
                            .font_weight(500)
                            .line_height(19.25)
                            .text_wrap(true)
                            .line_clamp(2),
                    )
                    .child(muted(line, 12.).w_full().truncate())
                    .on_click(with!([app, item] move || app.go(Route::Title(item.clone())))),
            )
    }))
}

/// Every source, on a line each.
fn playlists(app: &App) -> View {
    let count = app.sources.clone();
    let add = outline(Icon::Plus, "Add playlist").on_click(with!([app] move || app.go(Route::AddSource(None))));
    let title = column().gap(2.).child(section_title("Your playlists")).child(
        text_signal(move || counted(count.with(Vec::len) as u64, "source", "sources"))
            .text_size(14.)
            .text_color(rgb(MUTED)),
    );
    let lines = keyed(
        // A new name or a new date makes a new line.
        with!([app] move || {
            app.sources.with(|all| all.iter().map(|s| (s.id, s.name.clone(), s.source_type == SourceType::M3u)).collect())
        }),
        with!([app] move |(id, name, m3u): (i64, String, bool), cx| {
            column().w_full().items_stretch().child(playlist(&app, id, &name, m3u, cx)).child(divider())
        }),
    );
    column()
        .w_full()
        .items_stretch()
        .child(row().w_full().pb(16.).items_end().justify_between().child(title).child(add))
        .child(divider())
        .child(lines.flex_col().w_full().items_stretch())
}

fn playlist(app: &App, id: i64, name: &str, m3u: bool, cx: &mut Context) -> View {
    app.check_account(id);
    let kind = if m3u { "M3U" } else { "Xtream" };
    let status = text_signal(with!([app] move || match app.account(id) {
        Load::Ready(account) => match account.as_ref() {
            Some(account) => format!("{kind} · {}", subscription(account)),
            None => kind.to_owned(),
        },
        Load::Wait => kind.to_owned(),
        Load::Failed(_) => format!("{kind} · Status unavailable"),
    }));
    let part = |kind: Kind| {
        ghost(if kind == Kind::Live { "Live TV" } else { kind_name(kind) }).on_click(with!([app] move || {
            app.select_source(id);
            app.go(Route::Browse(kind));
        }))
    };
    let parts = [Kind::Live, Kind::Movie, Kind::Series].map(part);
    let actions = row().gap(4.).items_center().children(parts).child(more_menu(app, id, cx));
    row()
        .w_full()
        .py(16.)
        .gap(24.)
        .items_center()
        .child(on_hover(
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .gap(2.)
                .items_stretch()
                .cursor(Cursor::Pointer)
                .role(zgx::semantics::Role::Button)
                .accessible_label(name.to_owned())
                .child(text(name.to_owned()).text_size(16.).font_weight(600).letter_spacing(-0.4).truncate())
                .child(status.text_size(14.).text_color(rgb(MUTED)).truncate())
                .on_click(with!([app] move || {
                    app.select_source(id);
                    app.go(Route::Source);
                })),
            |part| Styles::new().text_color(mix(rgb(TEXT), rgb(PRIMARY), part)),
        ))
        .child(actions)
}

fn more_menu(app: &App, id: i64, cx: &mut Context) -> View {
    let line = |label: &'static str, color: Shade| {
        entry(label)
            .h(32.)
            .px(8.)
            .items_center()
            .rounded(4.)
            .hover(|s| s.bg(rgb(RAISED)))
            .child(text(label).text_size(14.).text_color(rgb(color)))
    };
    let source =
        with!([app] move || app.sources.with_untracked(|all| all.iter().find(|source| source.id == id).cloned()));
    let edit = with!([app, source] move || { app.editing.set(source()); });
    let open = cx.state(false);
    let style = opening(cx, &open);
    menu("More actions", open, ghost_icon(Icon::Ellipsis, 32., "More actions"))
        .reactive_style(style)
        .w(200.)
        .p(4.)
        .rounded(6.)
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .child(line("Edit", TEXT).on_click(edit))
        .child(line("Refresh catalog", TEXT).on_click(with!([app] move || app.sync(id))))
        .child(div().w_full().h(1.).my(4.).bg(rgb(BORDER)))
        .child(line("Delete", DANGER).on_click(with!([app] move || { app.deleting.set(source()); })))
}

pub fn subscription(account: &iptv_core::Account) -> String {
    let until = account.expires_at.and_then(crate::clock::date);
    match playback::subscription(account, now_ms() / 1000) {
        playback::Subscription::Active => match until {
            Some(until) => format!("Expires {until}"),
            None => "Active".into(),
        },
        playback::Subscription::EndsIn(0) => "Expires today".into(),
        playback::Subscription::EndsIn(1) => "Expires tomorrow".into(),
        playback::Subscription::EndsIn(days) => format!("Expires in {days} days"),
        playback::Subscription::Expired => "Expired".into(),
        playback::Subscription::Blocked => "Account blocked by the provider".into(),
    }
}
