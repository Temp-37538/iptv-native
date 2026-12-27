//! The page of a film or a series.
use super::{
    browse::filling,
    cards::{content_width, kind_icon, placeholder},
    header,
    parts::{NARROW, copy_link, counted, ghost, page_title, section_title},
    player,
    shell::TITLE_BAR,
};
use crate::{
    app::{App, Load, Peek, Spot, key},
    media::picture,
    motion::{Ease, QUICK, pulsing, watch_pointer, while_on},
    ui::{rgb, *},
    with,
};
use iptv_core::{
    Details, Episode, Item, Kind, Movie, Resume, Season, Series, Target,
    progress::{NextKind, episode_label},
    time::timestamp,
};
use std::{cell::Cell, collections::HashMap, rc::Rc};
use zgx::{
    compose::{RowAlign, ScrollIntoView, prelude::*},
    reactive::Signal,
    scene::{BoxShadow, Insets, Transform},
    theme::mix,
};

/// The poster beside the text, a part of a wide page, then over the text in a
/// narrower window.
const POSTER: f32 = 304.;
const POSTER_PART: f32 = 0.25;
const POSTER_WIDEST: f32 = 560.;
const POSTER_ALONE: f32 = 320.;
const GAP: f32 = 56.;
const SIDE_BY_SIDE: f32 = 1280.;
/// What stays above and below the picture for it to show whole, with a few lines
/// of text over it beside the poster.
const AROUND: f32 = TITLE_BAR + header::HEIGHT + 304.;
const AROUND_ALONE: f32 = TITLE_BAR + header::HEIGHT + 34.;

struct Film {
    movie: Movie,
    resume: Option<Resume>,
}

struct Show {
    series: Series,
    progress: HashMap<String, Resume>,
    next: Option<(String, NextKind)>,
}

/// The first answer: a page built on it stays, with what plays in it, when a
/// later one comes.
fn first<T: 'static>(app: &App, answer: &Signal<Load<T>>, cx: &mut Context) -> Signal<Load<T>> {
    let first = cx.state(Load::Wait);
    let effect = app.runtime.effect(with!([answer, first] move || {
        let answer = answer.get();
        if !matches!(first.get_untracked(), Load::Ready(_)) {
            first.set(answer);
        }
    }));
    cx.retain(effect);
    first
}

pub fn screen(app: &App, item: Rc<Item>, cx: &mut Context) -> View {
    let (offset, top) = (app.offset(Spot::Title(key(&item))), cx.state(0.));
    let waiting = move || page(top.clone(), waiting_title());
    // The page scrolls once it has its content: shorter, it would lose its
    // place.
    let body = match item.kind {
        Kind::Series => {
            let show = app.watch(
                cx,
                with!([app, item] move || {
                    app.version.get();
                    let (source, id) = (item.source_id, item.id.clone());
                    move |engine: &iptv_core::Engine| {
                        let series = engine.series(source, &id)?;
                        let progress = engine.series_progress(source, &id)?;
                        let next = engine.next_episode(source, &series)?;
                        Ok(Show { series, progress, next })
                    }
                }),
            );
            loaded_or(
                waiting,
                first(app, &show, cx),
                with!([app, item] move |first: Rc<Show>, _| {
                    page(offset.clone(), series_page(&app, &item, &first, &show, &offset))
                }),
            )
        }
        _ => {
            let film = app.watch(
                cx,
                with!([app, item] move || {
                    app.version.get();
                    let (source, id) = (item.source_id, item.id.clone());
                    move |engine: &iptv_core::Engine| {
                        let movie = engine.movie(source, &id)?;
                        Ok(Film { movie, resume: engine.resume(source, &Target::Movie { id })? })
                    }
                }),
            );
            loaded_or(
                waiting,
                first(app, &film, cx),
                with!([app, item] move |first: Rc<Film>, _| {
                    page(offset.clone(), film_page(&app, &item, &first.movie, &film))
                }),
            )
        }
    };
    filling(body)
}

fn non_empty<'a>(first: &'a str, second: &'a str) -> &'a str {
    if first.trim().is_empty() { second } else { first }
}

/// The poster on the left and what stays under it, the rest beside it.
fn layout(app: &App, item: &Rc<Item>, details: &Details, facts: Vec<String>, under: Option<View>, rest: View) -> View {
    let image = details.poster.clone().or_else(|| item.image.clone());
    let symbol = kind_icon(item.kind);
    let poster = switch(
        with!([app] move || poster_width(&app)),
        with!([app] move |width, _| {
            let size = (width - 2., width * 1.5 - 2.);
            let picture = picture(&app, image.as_deref(), ObjectFit::Cover, size, 15., placeholder(symbol, 48.));
            div().rounded(16.).border_1().border_color(fade(BORDER, 0.4)).shadow(deep_shadow()).child(picture)
        }),
    );
    let facts: Vec<View> = facts.into_iter().map(|fact| muted(fact, 12.).font_weight(500)).collect();
    let left = column()
        .shrink_0()
        .items_stretch()
        .child(poster)
        .when(!facts.is_empty(), |view| view.child(row().pt(20.).gap(24.).flex_wrap().justify_center().children(facts)))
        .child(
            row()
                .mt(20.)
                .pt(20.)
                .gap(8.)
                .justify_center()
                .border_edges(Insets { top: 1., ..Default::default() })
                .border_color(fade(BORDER, 0.5))
                // A series has no address of its own: its episodes do.
                .when(item.kind == Kind::Movie, |view| {
                    let target = Target::Movie { id: item.id.clone() };
                    view.child(copy_link(app, item.source_id, target, rgb(TEXT)))
                })
                .child(list_buttons(app, item)),
        )
        .when_some(under, |view, under| view.child(under.mt(20.)))
        .reactive_style(with!([app] move || match side_by_side(&app) {
            true => Styles::new().w(poster_width(&app)).sticky_top(24.),
            false => Styles::new().w(POSTER_ALONE).align_self(zgx::scene::Align::Center),
        }));
    let genres = details.genres.join(" · ").to_uppercase();
    let right = column()
        .min_w(0.)
        .items_stretch()
        .child(page_title(non_empty(&details.name, &item.name)))
        .when(!genres.is_empty(), |view| {
            view.child(muted(genres, 12.).font_weight(500).letter_spacing(0.3).text_wrap(true).pt(16.))
        })
        .when(!details.plot.trim().is_empty(), |view| {
            view.child(
                text(details.plot.trim().to_owned())
                    .text_size(15.6)
                    .line_height(25.35)
                    .text_wrap(true)
                    .text_color(fade(TEXT, 0.8))
                    .max_w(640.)
                    .pt(24.),
            )
        })
        .child(rest)
        .reactive_style(with!([app] move || Styles::new().w(text_width(&app))));
    div().w_full().child(left).child(right).reactive_style(with!([app] move || match side_by_side(&app) {
        true => Styles::new().flex_row().items_start().gap(GAP),
        false => Styles::new().flex_col().items_stretch().gap(40.),
    }))
}

fn side_by_side(app: &App) -> bool {
    app.viewport.get().0 >= SIDE_BY_SIDE
}

/// By steps, for the poster not to be drawn again at each point of a resize.
fn poster_width(app: &App) -> f32 {
    match side_by_side(app) {
        true => ((content_width(app) * POSTER_PART).clamp(POSTER, POSTER_WIDEST) / 8.).floor() * 8.,
        false => POSTER_ALONE,
    }
}

/// What the text and the picture beside the poster share.
fn text_width(app: &App) -> f32 {
    content_width(app) - if side_by_side(app) { poster_width(app) + GAP } else { 0. }
}

/// The picture of what plays, or its frame: as large as shows whole in the
/// window, by steps as well.
fn picture_size(app: &App) -> (f32, f32) {
    let around = if side_by_side(app) { AROUND } else { AROUND_ALONE };
    let whole = (app.viewport.get().1 - around) * 16. / 9.;
    let width = (text_width(app).min(whole.max(NARROW)) / 8.).floor() * 8.;
    (width, (width * 0.5625).round())
}

fn is_watching(app: &App, item: &Item) -> bool {
    app.playback.playing.with(|playing| playing.as_ref().is_some_and(|playing| playing.is_of(item)))
}

/// What plays, in the place of the frame.
fn watched(app: &App) -> View {
    player::screen(app)
        .rounded(16.)
        .overflow_hidden()
        .border_1()
        .border_color(fade(BORDER, 0.4))
        .shadow(deep_shadow())
        .reactive_style(with!([app] move || {
            let (width, height) = picture_size(&app);
            Styles::new().size(width, height)
        }))
        // Asked for from further down the page, or gone under the poster.
        .on_mount(with!([app] move |player| {
            let (node, first) = (player.clone(), Cell::new(true));
            player.retain(app.runtime.effect(with!([app] move || {
                let asked = app.title_asked.get();
                picture_size(&app);
                // Shown again as it was left: the page stays where it is.
                if app.title_shown.replace(asked) == asked && first.replace(false) {
                    return;
                }
                first.set(false);
                let node = node.clone();
                // Once it has its place in the page.
                app.tasks.spawn(async move {
                    zgx::timer::sleep(std::time::Duration::from_millis(30)).await;
                    node.scroll_into_view(ScrollIntoView { block: RowAlign::Nearest, ..Default::default() });
                });
            })));
        }))
}

fn deep_shadow() -> BoxShadow {
    BoxShadow { color: fade(SHADOW, 0.5), offset: Transform { x: 0., y: 25. }, blur_radius: 25., spread: -12. }
}

fn waiting_title() -> View {
    let text = column()
        .gap(16.)
        .child(block(380., 48., 6.))
        .child(block(140., 12., 4.))
        .child(block(560., 14., 4.).mt(12.))
        .child(block(600., 14., 4.))
        .child(block(420., 14., 4.));
    pulsing(
        row().gap(GAP).items_start().accessible_label("Loading").child(block(POSTER, POSTER * 1.5, 16.)).child(text),
    )
}

fn people(details: &Details) -> View {
    let parts = [("Director", &details.directors), ("Cast", &details.cast)];
    let parts: Vec<View> = parts
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(label, names)| {
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .gap(6.)
                .child(serif(label, 16.).line_height(24.).text_color(fade(TEXT, 0.8)))
                .child(text(names.join(", ")).text_size(14.).text_wrap(true).line_height(20.))
        })
        .collect();
    if parts.is_empty() {
        return column();
    }
    row()
        .w_full()
        .mt(32.)
        .py(24.)
        .gap(32.)
        .items_start()
        .border_edges(Insets { top: 1., bottom: 1., ..Default::default() })
        .border_color(fade(BORDER, 0.5))
        .children(parts)
}

fn film_page(app: &App, item: &Rc<Item>, movie: &Movie, film: &Signal<Load<Film>>) -> View {
    let details = &movie.details;
    let mut facts = Vec::new();
    if movie.duration > 0 {
        facts.push(duration(movie.duration));
    }
    facts.extend(details.release_date.get(..4).map(str::to_owned));
    let name = non_empty(&details.name, &item.name).to_owned();
    let play = with!([app, item] move || {
        app.play_title(&item, &name, Target::Movie { id: item.id.clone() });
    });
    // `None` while it plays.
    let resume = with!([app, item, film] move || match film.get() {
        _ if is_watching(&app, &item) => None,
        Load::Ready(film) => Some(film.resume),
        _ => Some(None),
    });
    // From the beginning: what was watched is forgotten first.
    let restart = with!([app, item, play] move || {
        let (source, id, play) = (item.source_id, item.id.clone(), play.clone());
        app.act(move |engine| engine.forget_progress(source, Kind::Movie, &id), move |_, _| play());
    });
    let title = row()
        .w_full()
        .items_center()
        .justify_between()
        .child(section_title("Watch"))
        .child(switch_or_none(resume.clone(), move |resume, _| {
            started(resume.flatten()).map(|_| ghost("Start over").on_click(restart.clone()))
        }));
    let shown = details.clone();
    let screen = switch(
        resume,
        with!([app, item] move |resume, _| match resume {
            Some(resume) => screen_frame(&app, &item, &shown, resume, play.clone()),
            None => watched(&app),
        }),
    );
    let rest = column().pt(40.).gap(12.).items_stretch().child(title).child(screen).child(people(details));
    layout(app, item, details, facts, None, rest)
}

/// Where to go on from, for a film left on the way.
fn started(resume: Option<Resume>) -> Option<Resume> {
    resume.filter(|resume| !resume.completed && resume.position > 0)
}

/// The film behind a play button, in the place where it plays.
fn screen_frame(
    app: &App,
    item: &Item,
    details: &Details,
    resume: Option<Resume>,
    play: impl Fn() + Clone + 'static,
) -> View {
    let started = started(resume);
    let label = match (started, resume) {
        (Some(resume), _) => format!("Resume at {}", timestamp(resume.position)),
        (None, Some(resume)) if resume.completed => "Watch again".into(),
        _ => "Play".into(),
    };
    let left = started
        .map(|resume| (resume.position as f32 / resume.duration.max(1) as f32, resume.duration - resume.position));
    // A backdrop fills the frame, a poster stands in its middle.
    let (image, fit) = match &details.backdrop {
        Some(backdrop) => (Some(backdrop.clone()), ObjectFit::Cover),
        None => (details.poster.clone().or_else(|| item.image.clone()), ObjectFit::Contain),
    };
    let app = app.clone();
    switch(with!([app] move || picture_size(&app)), move |(width, height), cx| {
        let over = cx.state(false);
        let part = while_on(cx, QUICK, Ease::Out, &over);
        let mark = move || {
            let part = part.get();
            Styles::new().bg(mix(rgba(0x0000_00a6), rgb(PRIMARY), part)).scale(1. + 0.05 * part)
        };
        let white = Shade::fixed(0xffffff);
        let button =
            row().size(64., 64.).rounded(32.).items_center().justify_center().reactive_style(mark).child(icon_filled(
                Icon::Play,
                24.,
                white,
            ));
        let size = (width - 2., height - 2.);
        plain(label.clone())
            .relative()
            .size(width, height)
            .rounded(16.)
            .overflow_hidden()
            .bg(rgb(SHADOW))
            .hover(|s| s.bg(rgb(SHADOW)))
            .border_1()
            .border_color(fade(BORDER, 0.4))
            .shadow(deep_shadow())
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
            .on_event(watch_pointer(over))
            .child(picture(&app, image.as_deref(), fit, size, 15., || row().bg(rgb(SHADOW))))
            .child(
                column()
                    .absolute()
                    .left(0.)
                    .top(0.)
                    .size(size.0, size.1)
                    .gap(12.)
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x0000_0040))
                    .child(button)
                    .child(text(label.clone()).text_size(14.).font_weight(500).text_color(rgb(white))),
            )
            .when_some(left, |view, (ratio, left)| {
                let left = text(format!("{} left", duration(left.max(0)))).text_size(12.).text_color(rgb(white));
                view.child(
                    column().absolute().left(16.).bottom(14.).gap(8.).child(left).child(bar(ratio, size.0 - 32.)),
                )
            })
            .on_click(play.clone())
    })
}

/// Built on the `first` answer; what was watched follows the `latest`.
fn series_page(
    app: &App,
    item: &Rc<Item>,
    first: &Rc<Show>,
    latest: &Signal<Load<Show>>,
    offset: &Signal<f32>,
) -> View {
    let details = &first.series.details;
    let mut facts: Vec<String> = details.release_date.get(..4).map(str::to_owned).into_iter().collect();
    let seasons = first.series.seasons.iter().filter(|season| season.number > 0).count();
    if seasons > 0 {
        facts.push(counted(seasons as u64, "season", "seasons"));
    }
    let name: Rc<str> = non_empty(&details.name, &item.name).into();
    // The answer to show now: a later one that failed changes nothing.
    let newest = with!([first] move |answer| match answer {
        Load::Ready(show) => show,
        _ => first.clone(),
    });
    let next = with!([app, item, name] move |show: &Show| {
        let (id, kind) = show.next.as_ref()?;
        let (season, episode) = show.series.episodes().find(|(_, episode)| episode.id == *id)?;
        let what = match kind {
            NextKind::Resume => "Resume",
            NextKind::Next => "Next episode",
            NextKind::Start => "Play",
            NextKind::Rewatch => "Watch again",
        };
        let place = format!("{} - E{:02}", season_name(season), episode.number);
        let target = Target::Episode { series_id: item.id.clone(), id: id.clone() };
        let title = format!("{name} {}", episode_label(season.number, episode.number));
        let play = with!([app, item] move || app.play_title(&item, &title, target.clone()));
        Some(resume_button(&app, what, &place, show.progress.get(id).copied()).on_click(play))
    });
    let next =
        switch_or_none(with!([latest] move || latest.get()), with!([newest] move |answer, _| next(&newest(answer))));
    let list = switch(
        with!([latest] move || latest.get()),
        with!([app, item, offset] move |answer, _| {
            let show = newest(answer);
            let seasons = &show.series.seasons;
            let parts: Vec<View> =
                seasons.iter().map(|season| season_part(&app, &item, &show, season, &name, &offset)).collect();
            column()
                .w_full()
                .gap(48.)
                .items_stretch()
                .when(parts.is_empty(), |view| view.child(muted("No seasons available.", 14.)))
                .children(parts)
        }),
    );
    let player = switch_or_none(
        with!([app, item] move || is_watching(&app, &item)),
        with!([app] move |on, _| on.then(|| row().pt(40.).child(watched(&app)))),
    );
    let rest = column().items_stretch().child(player).child(people(details)).child(list.w_full().pt(48.));
    layout(app, item, details, facts, Some(next), rest)
}

/// The episode to go on with, under the poster.
fn resume_button(app: &App, what: &str, place: &str, resume: Option<Resume>) -> View {
    let ratio = resume
        .filter(|r| !r.completed && r.position > 0 && r.duration > 0)
        .map(|r| r.position as f32 / r.duration as f32);
    let view = plain(format!("{what}, {place}"))
        .relative()
        .w_full()
        .px(12.)
        .py(10.)
        .gap(12.)
        .items_center()
        .justify_start()
        .rounded(6.)
        .overflow_hidden()
        .border_1()
        .border_color(fade(BORDER, 0.4))
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
        .child(icon(Icon::Play, 16., PRIMARY))
        .child(
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .items_stretch()
                .child(muted(what, 12.).line_height(16.))
                .child(text(place.to_owned()).text_size(14.).line_height(20.).font_weight(500).truncate()),
        )
        .when_some(ratio, |view, ratio| {
            // As wide as the poster over it, inside the border.
            let line = switch(with!([app] move || poster_width(&app) - 2.), move |width, _| bar(ratio, width).h(2.));
            view.child(row().absolute().left(0.).bottom(0.).child(line))
        });
    tinted(view, fade(RAISED, 0.), fade(RAISED, 0.4))
}

fn season_name(season: &Season) -> String {
    if season.number == 0 { "Specials".into() } else { format!("Season {}", season.number) }
}

/// A season: its title, then its episodes on two columns, only those in sight
/// being built.
fn season_part(
    app: &App,
    item: &Rc<Item>,
    show: &Rc<Show>,
    season: &Season,
    name: &Rc<str>,
    offset: &Signal<f32>,
) -> View {
    let number = season.number;
    let seen = |episode: &Episode| show.progress.get(&episode.id).is_some_and(|resume| resume.completed);
    let all = !season.episodes.is_empty() && season.episodes.iter().all(seen);
    let ids = season.episodes.iter().map(|episode| episode.id.clone()).collect();
    let label = if all { "Mark as unwatched" } else { "Mark as watched" };
    let title = row()
        .w_full()
        .pb(12.)
        .items_center()
        .justify_between()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(fade(BORDER, 0.5))
        .child(section_title(&season_name(season)))
        .child(
            row()
                .gap(12.)
                .items_center()
                .child(muted(counted(season.episodes.len() as u64, "episode", "episodes"), 12.).font_weight(500))
                .when(!season.episodes.is_empty(), |view| {
                    view.child(ghost(label).h(24.).px(8.).on_click(mark(
                        app,
                        item,
                        ids,
                        !all,
                        Some(season_name(season)),
                    )))
                }),
        );
    if season.episodes.is_empty() {
        return column()
            .items_stretch()
            .child(title)
            .child(muted("No episodes available for this season.", 14.).py(24.));
    }
    // Every line of a season is as tall as its fullest.
    let any = |test: &dyn Fn(&Episode) -> bool| season.episodes.iter().any(test);
    let plot = any(&|episode| !episode.plot.trim().is_empty());
    let started = |episode: &Episode| show.progress.get(&episode.id).is_some_and(|r| !r.completed && r.position > 0);
    let time = any(&|episode| episode.duration > 0 || started(episode));
    let height = 52. + if plot { 43. } else { 0. } + if time { 22. } else { 0. };
    let rows = season.episodes.len().div_ceil(2);
    let build = with!([app, item, show, name] move |_: Signal<usize>, at: usize, _: &mut Context| {
        let Some(season) = show.series.seasons.iter().find(|season| season.number == number) else { return row() };
        let cell = |at: usize| match season.episodes.get(at) {
            Some(episode) => episode_cell(&app, &item, &show, season, episode, &name),
            None => div(),
        };
        let line = || Insets { bottom: 1., ..Default::default() };
        let half = |view: View| view.flex_grow(1.).flex_basis(0.).min_w(0.).h_full();
        row()
            .w_full()
            .h(height)
            .items_stretch()
            .border_edges(line())
            .border_color(fade(BORDER, 0.4))
            .child(half(cell(at * 2)))
            .child(div().w(1.).h_full().bg(fade(BORDER, 0.4)))
            .child(half(cell(at * 2 + 1)))
    });
    let list = virtual_list(offset.clone(), height, 4, move || rows, |at| at, build).virtualize_in_ancestor().w_full();
    column().items_stretch().child(title).child(list)
}

/// Marks episodes as watched, or not. A whole `season` can be taken back; for
/// one episode, its button does it.
fn mark(app: &App, item: &Rc<Item>, ids: Vec<String>, watched: bool, season: Option<String>) -> impl Fn() + 'static {
    with!([app, item] move || {
        let (source, series, ids) = (item.source_id, item.id.clone(), ids.clone());
        let work = move |engine: &iptv_core::Engine| {
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            engine.mark_episodes(source, &series, &ids, watched)
        };
        match &season {
            Some(season) => {
                let state = if watched { "watched" } else { "unwatched" };
                app.act_undoable(work, format!("{season} marked as {state}"), App::changed);
            }
            None => app.act(work, |app, _| app.changed()),
        }
    })
}

fn episode_cell(app: &App, item: &Rc<Item>, show: &Show, season: &Season, episode: &Episode, name: &str) -> View {
    let resume = show.progress.get(&episode.id).copied();
    let watched = resume.is_some_and(|resume| resume.completed);
    let started = started(resume);
    let title = format!("{name} {}", episode_label(season.number, episode.number));
    let target = Target::Episode { series_id: item.id.clone(), id: episode.id.clone() };
    let copy = copy_link(app, item.source_id, target.clone(), fade(MUTED, 0.4));
    let play = with!([app, item] move || app.play_title(&item, &title, target.clone()));
    let heading = match episode.title.trim() {
        "" => format!("Episode {}", episode.number),
        title => title.to_owned(),
    };
    let times = [
        (episode.duration > 0).then(|| duration(episode.duration)),
        started.map(|resume| format!("stopped at {}", timestamp(resume.position))),
    ];
    let times = times.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let ratio = started.filter(|r| r.duration > 0).map(|r| r.position as f32 / r.duration as f32);
    let label = if watched { "Mark as unwatched" } else { "Mark as watched" };
    let check = icon_plain(Icon::Check, 16.).text_color(if watched { rgb(PRIMARY) } else { fade(MUTED, 0.4) });
    let check = plain(label).size(32., 32.).shrink_0().rounded(6.).items_center().justify_center().child(check);
    let check = tinted(check, fade(RAISED, 0.), fade(RAISED, 0.5))
        .on_click(mark(app, item, vec![episode.id.clone()], !watched, None))
        .tooltip(label);
    let plot = episode.plot.trim().to_owned();
    let words = column()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .items_stretch()
        .child(text(heading.clone()).text_size(14.).line_height(19.25).font_weight(500).truncate())
        .when(!plot.is_empty(), |view| {
            view.child(muted(plot, 12.).line_height(19.5).text_wrap(true).line_clamp(2).pt(4.))
        })
        .when(!times.is_empty(), |view| {
            view.child(
                row()
                    .pt(6.)
                    .gap(4.)
                    .items_center()
                    .child(icon(Icon::Clock, 12., MUTED))
                    .child(muted(times, 11.2).line_height(16.).font_weight(500))
                    .when_some(ratio, |view, ratio| view.child(row().pl(8.).child(bar(ratio, 80.).h(2.)))),
            )
        });
    let number = text(format!("{:02}", episode.number)).pt(2.).shrink_0().text_size(12.).font_weight(500);
    let view = row()
        .p(16.)
        .gap(14.)
        .items_start()
        .cursor(Cursor::Pointer)
        .role(zgx::semantics::Role::Button)
        .accessible_label(format!("Play {heading}"))
        .child(number.letter_spacing(0.6).text_color(fade(MUTED, 0.7)))
        .child(words)
        .child(row().shrink_0().child(copy).child(check));
    tinted(view, fade(RAISED, 0.), fade(RAISED, 0.4)).on_click(play)
}
