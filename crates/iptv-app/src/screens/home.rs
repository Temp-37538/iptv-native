//! The home page: what was started, and the account.
use super::cards::{kind_name, placeholder};
use crate::{
    app::{App, Load, Route},
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{Continue, Item, Kind, Target, playback, time::now_ms};
use std::rc::Rc;
use zgx::{compose::prelude::*, reactive::Signal};

const CARD_SIZE: (f32, f32) = (268., 151.);

pub fn screen(app: &App, cx: &mut Context) -> View {
    let quick = |symbol: Icon, label: &'static str, route: Route| {
        secondary(Some(symbol), label).on_click(with!([app] move || app.go(route.clone())))
    };
    let started = app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            |engine: &iptv_core::Engine| engine.continue_watching(20)
        }),
    );
    let rail_offset = cx.state(0.);
    let content = column()
        .gap(0.)
        .items_stretch()
        .child(
            column()
                .gap(12.)
                .pb(36.)
                .child(serif("Bon retour", 52.).heading(1))
                .child(muted("Reprenez où vous en étiez, ou trouvez autre chose à regarder.", 15.))
                .child(
                    row()
                        .pt(10.)
                        .gap(10.)
                        .flex_wrap()
                        .child(quick(Icon::Search, "Recherche", Route::Search))
                        .child(quick(Icon::Heart, "Favoris", Route::Favorites))
                        .child(quick(Icon::Bookmark, "À regarder plus tard", Route::WatchLater)),
                ),
        )
        .child(
            switch_or_none(
                move || started.get(),
                with!([app] move |started: Load<Vec<Continue>>, _| match started {
                    Load::Ready(list) if !list.is_empty() => Some(rail(&app, list, rail_offset.clone()).pb(36.)),
                    _ => None,
                }),
            )
            .w_full()
            .items_stretch(),
        )
        .child(catalogue(app, cx));
    page(cx.state(0.), content)
}

fn rail(app: &App, list: Rc<Vec<Continue>>, offset: Signal<f32>) -> View {
    let step = with!([offset] move |by: f32| with!([offset] move || { offset.update(|at| *at = (*at + by).max(0.)); }));
    let wide = list.len() as f32 * (CARD_SIZE.0 + 16.);
    let arrows = with!([app] move || app.viewport.get().0 - super::shell::SIDEBAR_WIDTH < wide);
    let cards: Vec<View> = list.iter().map(|entry| card(app, entry)).collect();
    column()
        .gap(16.)
        .items_stretch()
        .child(row().w_full().h(34.).items_center().justify_between().child(section("Continuer à regarder")).child(
            switch_or_none(arrows, move |shown, _| {
                shown.then(|| {
                    row()
                        .gap(4.)
                        .child(icon_button(Icon::ChevronLeft, "Précédents").on_click(step(-568.)))
                        .child(icon_button(Icon::ChevronRight, "Suivants").on_click(step(568.)))
                })
            }),
        ))
        .child(scroll_x(offset).w_full().child(row().gap(16.).children(cards)))
}

fn card(app: &App, entry: &Continue) -> View {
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
        (0, _) => Some("À suivre".to_owned()),
        (position, length) if length > position => Some(format!("{} restantes", duration(length - position))),
        _ => None,
    };
    let kind = label.unwrap_or_else(|| "Film".into());
    let line = [Some(kind), left].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let play = with!([app, item] move || app.play(item.source_id, &name, target.clone()));
    let forget = with!([app, item] move || {
        let (source_id, kind, id) = crate::app::key(&item);
        app.act(move |engine| engine.forget_progress(source_id, kind, &id), |app, ()| app.progress_changed());
    });
    let ratio = if entry.duration > 0 { entry.position as f32 / entry.duration as f32 } else { 0. };
    component(with!([app] move |cx| {
        let over = cx.state(false);
        let watch_pointer = with!([over] move |event: &mut zgx::input::EventContext| match event.event {
            zgx::input::InputEvent::PointerEnter => { over.set(true); }
            zgx::input::InputEvent::PointerLeave => { over.set(false); }
            _ => {}
        });
        let picture = div()
            .relative()
            .size(CARD_SIZE.0, CARD_SIZE.1)
            .rounded(14.)
            .overflow_hidden()
            .border_1()
            .border_color(rgb(BORDER))
            .child(picture(&app, item.image.as_deref(), ObjectFit::Cover, CARD_SIZE, 13., placeholder(Icon::Film, 28.)))
            .child(
                plain(format!("Lire {}", item.name))
                    .absolute()
                    .left(0.)
                    .top(0.)
                    .size(CARD_SIZE.0, CARD_SIZE.1)
                    .items_center()
                    .justify_center()
                    .bg(fade(BACKGROUND, 0.18))
                    .hover(|s| s.bg(fade(BACKGROUND, 0.42)))
                    .child(
                        row()
                            .size(48., 48.)
                            .rounded(24.)
                            .items_center()
                            .justify_center()
                            .bg(rgb(PRIMARY))
                            .child(icon_filled(Icon::Play, 19., ON_PRIMARY)),
                    )
                    .on_click(play),
            )
            .when(ratio > 0., |view| {
                view.child(row().absolute().left(12.).bottom(12.).child(bar(ratio, CARD_SIZE.0 - 26.)))
            })
            .child(switch_or_none(with!([over] move || over.get()), move |shown, _| {
                shown.then(|| {
                    icon_button(Icon::X, "Retirer de la liste")
                        .absolute()
                        .top(8.)
                        .right(8.)
                        .size(28., 28.)
                        .bg(fade(BACKGROUND, 0.8))
                        .on_click(forget.clone())
                })
            }));
        column()
            .w(CARD_SIZE.0)
            .shrink_0()
            .gap(10.)
            .on_event(watch_pointer)
            .child(picture)
            .child(
                column()
                    .w_full()
                    .gap(3.)
                    .cursor(Cursor::Pointer)
                    .child(text(item.name.clone()).w_full().font_weight(500).truncate())
                    .child(muted(line, 12.))
                    .on_click(with!([app, item] move || app.go(Route::Title(item.clone())))),
            )
    }))
}

/// How many titles each part holds, and the subscription.
fn catalogue(app: &App, cx: &mut Context) -> View {
    let counts = app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            let source = app.source.get();
            move |engine: &iptv_core::Engine| {
                let Some(id) = source else { return Ok([0; 3]) };
                let mut counts = [0; 3];
                for (count, kind) in counts.iter_mut().zip([Kind::Live, Kind::Movie, Kind::Series]) {
                    *count = engine.categories(id, kind)?.iter().map(|category| category.count).sum();
                }
                Ok(counts)
            }
        }),
    );
    let account = app.watch(
        cx,
        with!([app] move || {
            let source = app.source.get();
            move |engine: &iptv_core::Engine| source.map_or(Ok(None), |id| engine.account(id))
        }),
    );
    let app = app.clone();
    let tile = move |symbol: Icon, kind: Kind, count: u64| {
        plain(kind_name(kind))
            .flex_grow(1.)
            .flex_basis(0.)
            .p(20.)
            .gap(16.)
            .items_center()
            .justify_start()
            .rounded(16.)
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgb(BORDER))
            .hover(|s| s.border_color(fade(PRIMARY, 0.6)))
            .child(icon(symbol, 22., PRIMARY))
            .child(
                column()
                    .gap(2.)
                    .items_start()
                    .child(serif(kind_name(kind), 22.))
                    .child(muted(if count == 0 { "Rien pour l'instant".into() } else { thousands(count) }, 13.)),
            )
            .on_click(with!([app] move || app.go(Route::Browse(kind))))
    };
    column()
        .gap(16.)
        .items_stretch()
        .child(row().w_full().items_center().justify_between().child(section("Votre catalogue")).child(switch_or_none(
            move || account.get(),
            |account, _| match account {
                Load::Ready(account) => account.as_ref().as_ref().map(|account| muted(subscription(account), 13.)),
                _ => None,
            },
        )))
        .child(loaded(counts, move |counts: Rc<[u64; 3]>, _| {
            row()
                .w_full()
                .gap(16.)
                .child(tile(Icon::Tv, Kind::Live, counts[0]))
                .child(tile(Icon::Movies, Kind::Movie, counts[1]))
                .child(tile(Icon::Series, Kind::Series, counts[2]))
        }))
}

pub fn subscription(account: &iptv_core::Account) -> String {
    let until = account.expires_at.and_then(crate::clock::date);
    match playback::subscription(account, now_ms() / 1000) {
        playback::Subscription::Active => match until {
            Some(until) => format!("Abonnement actif jusqu'au {until}"),
            None => "Abonnement actif".into(),
        },
        playback::Subscription::EndsIn(0) => "Abonnement terminé aujourd'hui".into(),
        playback::Subscription::EndsIn(1) => "Abonnement terminé demain".into(),
        playback::Subscription::EndsIn(days) => format!("Abonnement terminé dans {days} jours"),
        playback::Subscription::Expired => "Abonnement expiré".into(),
        playback::Subscription::Blocked => "Compte bloqué par le fournisseur".into(),
    }
}
