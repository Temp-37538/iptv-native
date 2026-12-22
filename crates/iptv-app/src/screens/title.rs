//! The page of a film or a series.
use super::cards::{kind_icon, placeholder};
use crate::{
    app::{App, Peek, key},
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{
    Details, Episode, Item, Kind, Movie, Resume, Season, Series, Target,
    progress::{NextKind, episode_label},
    time::timestamp,
};
use std::{collections::HashMap, rc::Rc};
use zgx::compose::prelude::*;

const POSTER: (f32, f32) = (270., 405.);

struct Film {
    movie: Movie,
    resume: Option<Resume>,
}

struct Show {
    series: Series,
    progress: HashMap<String, Resume>,
    next: Option<(String, NextKind)>,
}

pub fn screen(app: &App, item: Rc<Item>, cx: &mut Context) -> View {
    let body = match item.kind {
        Kind::Series => {
            // The season looked at stays when an episode is marked.
            let season = cx.state(None::<i64>);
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
            loaded(show, with!([app, item] move |show: Rc<Show>, _| series_page(&app, &item, &show, &season)))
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
            loaded(film, with!([app, item] move |film: Rc<Film>, _| film_page(&app, &item, &film)))
        }
    };
    page(cx.state(0.), body)
}

fn non_empty<'a>(first: &'a str, second: &'a str) -> &'a str {
    if first.trim().is_empty() { second } else { first }
}

/// The poster on the left, the rest beside it.
fn layout(app: &App, item: &Rc<Item>, details: &Details, facts: Vec<String>, rest: View) -> View {
    let image = details.poster.as_deref().or(item.image.as_deref());
    let mut facts: Vec<View> = facts.into_iter().map(|fact| muted(fact, 13.)).collect();
    if let Some(rating) = details.rating.or(item.rating).filter(|rating| *rating > 0.) {
        let rating = format!("{rating:.1}").replace('.', ",");
        facts.push(row().gap(5.).items_center().child(icon_filled(Icon::Star, 12., GOLD)).child(muted(rating, 13.)));
    }
    let left = column()
        .w(POSTER.0)
        .shrink_0()
        .gap(18.)
        .items_center()
        .child(div().rounded(18.).border_1().border_color(rgb(BORDER)).child(picture(
            app,
            image,
            ObjectFit::Cover,
            (POSTER.0 - 2., POSTER.1 - 2.),
            17.,
            placeholder(kind_icon(item.kind), 44.),
        )))
        .child(row().gap(16.).flex_wrap().justify_center().children(facts))
        .child(list_buttons(app, key(item)));
    let genres = details.genres.join(" · ");
    let right = column()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .max_w(860.)
        .items_stretch()
        .child(serif(non_empty(&details.name, &item.name), 46.).heading(1))
        .when(!genres.is_empty(), |view| view.child(muted(genres, 13.).font_weight(500).text_wrap(true).pt(12.)))
        .when(!details.plot.trim().is_empty(), |view| {
            view.child(
                text(details.plot.trim().to_owned())
                    .text_size(15.)
                    .line_height(25.)
                    .text_wrap(true)
                    .text_color(fade(TEXT, 0.82))
                    .max_w(680.)
                    .pt(20.),
            )
        })
        .child(rest)
        .child(people(details));
    row().w_full().gap(48.).items_start().child(left).child(right)
}

fn people(details: &Details) -> View {
    let parts = [("Réalisation", &details.directors), ("Distribution", &details.cast)];
    let parts: Vec<View> = parts
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(label, names)| {
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .gap(6.)
                .child(serif(label, 18.).text_color(fade(TEXT, 0.82)))
                .child(muted(names.join(", "), 14.).text_wrap(true).line_height(21.))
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
        .border_edges(zgx::scene::Insets { top: 1., bottom: 1., ..Default::default() })
        .border_color(rgb(BORDER))
        .children(parts)
}

fn film_page(app: &App, item: &Rc<Item>, film: &Film) -> View {
    let details = &film.movie.details;
    let mut facts = Vec::new();
    if film.movie.duration > 0 {
        facts.push(duration(film.movie.duration));
    }
    facts.extend(details.release_date.get(..4).map(str::to_owned));
    let name = non_empty(&details.name, &item.name).to_owned();
    let play = with!([app, item] move || {
        app.play(item.source_id, &name, Target::Movie { id: item.id.clone() });
    });
    let started = film.resume.filter(|resume| !resume.completed && resume.position > 0);
    let label = match (started, film.resume) {
        (Some(resume), _) => format!("Reprendre à {}", timestamp(resume.position)),
        (None, Some(resume)) if resume.completed => "Revoir".into(),
        _ => "Lire".into(),
    };
    // From the beginning: what was watched is forgotten first.
    let restart = with!([app, item, play] move || {
        let (source, id, play) = (item.source_id, item.id.clone(), play.clone());
        app.act(move |engine| engine.forget_progress(source, Kind::Movie, &id), move |_, ()| play());
    });
    let actions = column()
        .pt(28.)
        .gap(16.)
        .items_stretch()
        .child(
            row()
                .gap(10.)
                .flex_wrap()
                .child(primary(Some(Icon::Play), &label).h(46.).px(24.).rounded(23.).on_click(play))
                .when(started.is_some(), |view| {
                    view.child(secondary(None, "Depuis le début").h(46.).rounded(23.).on_click(restart))
                }),
        )
        .when_some(started, |view, resume| {
            let left = (resume.duration - resume.position).max(0);
            view.child(
                row()
                    .gap(14.)
                    .items_center()
                    .child(bar(resume.position as f32 / resume.duration.max(1) as f32, 260.))
                    .child(muted(format!("{} restantes", duration(left)), 13.)),
            )
        });
    layout(app, item, details, facts, actions)
}

fn series_page(app: &App, item: &Rc<Item>, show: &Rc<Show>, chosen: &zgx::reactive::Signal<Option<i64>>) -> View {
    let details = &show.series.details;
    let mut facts: Vec<String> = details.release_date.get(..4).map(str::to_owned).into_iter().collect();
    let seasons = show.series.seasons.iter().filter(|season| season.number > 0).count();
    if seasons > 0 {
        facts.push(format!("{seasons} saison{}", if seasons > 1 { "s" } else { "" }));
    }
    let name: Rc<str> = non_empty(&details.name, &item.name).into();
    let next = show.next.as_ref().and_then(|(id, kind)| {
        let (season, episode) = show.series.episodes().find(|(_, episode)| episode.id == *id)?;
        let label = episode_label(season.number, episode.number);
        let text = match kind {
            NextKind::Resume => format!("Reprendre {label}"),
            NextKind::Next => format!("Lire la suite, {label}"),
            NextKind::Start => format!("Commencer, {label}"),
            NextKind::Rewatch => "Revoir depuis le début".into(),
        };
        Some((season.number, text, format!("{name} {label}"), id.clone()))
    });
    if chosen.get_untracked().is_none() {
        let first = show.series.seasons.first().map(|season| season.number);
        chosen.set(next.as_ref().map(|next| next.0).or(first));
    }
    let button = next.map(|(_, label, title, id)| {
        let target = Target::Episode { series_id: item.id.clone(), id };
        primary(Some(Icon::Play), &label)
            .h(46.)
            .px(24.)
            .rounded(23.)
            .on_click(with!([app, item] move || app.play(item.source_id, &title, target.clone())))
    });
    let tabs: Vec<View> = show
        .series
        .seasons
        .iter()
        .map(|season| {
            let number = season.number;
            let label = if number == 0 { "Hors saison".to_owned() } else { format!("Saison {number}") };
            pill(&label, with!([chosen] move || chosen.get() == Some(number))).on_click(with!([chosen] move || {
                chosen.set(Some(number));
            }))
        })
        .collect();
    let list = switch(
        with!([chosen] move || chosen.get()),
        with!([app, item, show, name] move |number, _| {
            match show.series.seasons.iter().find(|season| Some(season.number) == number) {
                Some(season) => episodes(&app, &item, &show, season, &name),
                None => muted("Le fournisseur ne donne aucun épisode pour cette série.", 14.),
            }
        }),
    );
    let rest = column()
        .pt(28.)
        .gap(24.)
        .items_stretch()
        .when_some(button, |view, button| view.child(row().child(button)))
        .child(
            column()
                .gap(14.)
                .items_stretch()
                .child(section("Épisodes"))
                .child(row().gap(8.).flex_wrap().children(tabs)),
        )
        .child(list.w_full());
    layout(app, item, details, facts, rest)
}

fn episodes(app: &App, item: &Rc<Item>, show: &Rc<Show>, season: &Season, name: &Rc<str>) -> View {
    let seen = |episode: &Episode| show.progress.get(&episode.id).is_some_and(|resume| resume.completed);
    let all = season.episodes.iter().all(seen);
    let mark = |ids: Vec<String>, watched: bool| {
        with!([app, item] move || {
            let (source, series, ids) = (item.source_id, item.id.clone(), ids.clone());
            app.act(
                move |engine| {
                    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                    engine.mark_episodes(source, &series, &ids, watched)
                },
                |app, ()| app.progress_changed(),
            );
        })
    };
    let everything = season.episodes.iter().map(|episode| episode.id.clone()).collect();
    let lines = season.episodes.iter().map(|episode| {
        let resume = show.progress.get(&episode.id).copied();
        let watched = seen(episode);
        let label = episode_label(season.number, episode.number);
        let title = format!("{name} {label}");
        let target = Target::Episode { series_id: item.id.clone(), id: episode.id.clone() };
        let play = with!([app, item] move || app.play(item.source_id, &title, target.clone()));
        let heading = match episode.title.trim() {
            "" => format!("Épisode {}", episode.number),
            title => format!("{}. {title}", episode.number),
        };
        let about = [
            (episode.duration > 0).then(|| duration(episode.duration)),
            resume.filter(|r| !r.completed && r.position > 0).map(|r| format!("arrêté à {}", timestamp(r.position))),
            watched.then(|| "vu".to_owned()),
        ];
        let about = about.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let ratio = resume.filter(|r| !r.completed && r.duration > 0).map(|r| r.position as f32 / r.duration as f32);
        let still = div()
            .relative()
            .size(128., 72.)
            .shrink_0()
            .rounded(10.)
            .overflow_hidden()
            .child(picture(
                app,
                episode.image.as_deref(),
                ObjectFit::Cover,
                (128., 72.),
                10.,
                placeholder(Icon::Play, 20.),
            ))
            .when_some(ratio, |view, ratio| view.child(row().absolute().left(8.).bottom(8.).child(bar(ratio, 112.))));
        let toggle = switch(|| (), {
            let mark = mark(vec![episode.id.clone()], !watched);
            move |(), _| {
                let label = if watched { "Marquer comme non vu" } else { "Marquer comme vu" };
                icon_button(Icon::Done, label)
                    .when(watched, |view| view.bg(fade(PRIMARY, 0.2)))
                    .on_click(mark.clone())
                    .tooltip(label)
            }
        });
        row()
            .w_full()
            .p(10.)
            .gap(18.)
            .items_center()
            .rounded(14.)
            .hover(|s| s.bg(rgb(CARD)))
            .child(
                row()
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .min_w(0.)
                    .gap(18.)
                    .items_center()
                    .cursor(Cursor::Pointer)
                    .role(zgx::semantics::Role::Button)
                    .accessible_label(format!("Lire {heading}"))
                    .child(still)
                    .child(
                        column()
                            .flex_grow(1.)
                            .flex_basis(0.)
                            .min_w(0.)
                            .gap(5.)
                            .items_stretch()
                            .child(text(heading).font_weight(500).truncate())
                            .when(!about.is_empty(), |view| view.child(muted(about, 12.)))
                            .when(!episode.plot.trim().is_empty(), |view| {
                                let plot = episode.plot.trim().to_owned();
                                view.child(muted(plot, 13.).text_wrap(true).line_clamp(2).line_height(19.))
                            }),
                    )
                    .on_click(play),
            )
            .child(toggle)
    });
    let label = if all { "Tout marquer comme non vu" } else { "Tout marquer comme vu" };
    column()
        .w_full()
        .gap(6.)
        .items_stretch()
        .children(lines.collect::<Vec<_>>())
        .child(row().pt(10.).child(secondary(Some(Icon::Done), label).on_click(mark(everything, !all))))
}
