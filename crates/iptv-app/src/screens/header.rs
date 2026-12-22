//! The header: where the user is, the way back and the way home.
use super::add_source;
use crate::{
    app::{App, Route},
    motion::opening,
    ui::{rgb, *},
    with,
};
use iptv_core::Kind;
use zgx::{compose::prelude::*, scene::Insets};

pub const HEIGHT: f32 = 64.;
/// Under this window width, the crumbs in the middle go behind a menu.
const ALL_CRUMBS: f32 = 1024.;

#[derive(Debug, Clone, PartialEq)]
struct Crumb {
    label: String,
    route: Route,
}

/// The way to a screen, from the home page to itself.
fn crumbs(route: &Route, source: Option<String>) -> Vec<Crumb> {
    let crumb = |label: &str, route: &Route| Crumb { label: label.to_owned(), route: route.clone() };
    let part = |kind: Kind| {
        let label = match kind {
            Kind::Live => "Chaînes",
            Kind::Movie => "Films",
            Kind::Series => "Séries",
        };
        (label, Route::Browse(kind))
    };
    let home = crumb("Accueil", &Route::Home);
    let ((label, section), of_source, title) = match route {
        Route::Home => return vec![home],
        Route::Source => return [home].into_iter().chain(source.map(|name| crumb(&name, route))).collect(),
        Route::Browse(kind) => (part(*kind), true, None),
        Route::Category { kind, name, .. } => (part(*kind), true, Some(crumb(name, route))),
        Route::Title(item) | Route::Channel { item, .. } => (part(item.kind), true, Some(crumb(&item.name, route))),
        Route::Search => (("Recherche", Route::Search), true, None),
        // These two list every source.
        Route::Favorites => (("Favoris", Route::Favorites), false, None),
        Route::WatchLater => (("À regarder plus tard", Route::WatchLater), false, None),
        Route::Settings => (("Réglages", Route::Settings), false, None),
        Route::AddSource(kind) => {
            let form = kind.map(|kind| crumb(add_source::title(kind), route));
            (("Ajouter une source", Route::AddSource(None)), false, form)
        }
    };
    let source = source.filter(|_| of_source).map(|name| crumb(&name, &section));
    let category = match route {
        Route::Channel { category: Some((id, name)), .. } => {
            Some(crumb(name, &Route::Category { kind: Kind::Live, id: id.clone(), name: name.clone() }))
        }
        _ => None,
    };
    [home, crumb(label, &section)].into_iter().chain(source).chain(category).chain(title).collect()
}

pub fn header(app: &App) -> View {
    let trail = with!([app] move || {
        let mut route = app.route.get();
        if let (Route::Channel { item, .. }, Some(now)) = (&mut route, app.channel.get()) {
            *item = now;
        }
        let id = match &route {
            Route::Title(item) | Route::Channel { item, .. } => Some(item.source_id),
            _ => app.source.get(),
        };
        let source = app.sources.with(|all| all.iter().find(|s| Some(s.id) == id).map(|s| s.name.clone()));
        (crumbs(&route, source), app.viewport.get().0 < ALL_CRUMBS)
    });
    let back = switch_or_none(
        with!([app] move || app.can_go_back.get()),
        with!([app] move |can, _| {
            can.then(|| {
                ghost(Icon::ArrowLeft, "Retour")
                    .on_click(with!([app] move || app.back()))
                    .tooltip("Retour (Alt + ←)")
            })
        }),
    );
    let home = ghost(Icon::Home, "Accueil").on_click(with!([app] move || app.go(Route::Home))).tooltip("Accueil");
    row()
        .w_full()
        .h(HEIGHT)
        .shrink_0()
        .pl(4.)
        .gap(4.)
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(rgb(BORDER))
        // Clear of the window's own buttons.
        .reactive_style(with!([app] move || {
            let buttons = app.controls.get().map_or(0., |buttons| buttons.width + 24.);
            Styles::new().pr(buttons.max(40.))
        }))
        .window_drag()
        // In the margin: the way back never moves the crumbs.
        .child(row().size(32., 32.).shrink_0().child(back))
        .child(
            switch(trail, with!([app] move |(crumbs, narrow), _| breadcrumb(&app, crumbs, narrow)))
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.),
        )
        .child(home)
}

/// A square button with an icon, as the site's in its header and sidebar.
pub fn ghost(symbol: Icon, label: &str) -> View {
    ghost_frame(label).child(icon_plain(symbol, 16.))
}

/// The same without its icon.
pub fn ghost_frame(label: &str) -> View {
    let view = plain(label)
        .size(32., 32.)
        .shrink_0()
        .rounded(6.)
        .items_center()
        .justify_center()
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Inside));
    tinted(view, fade(RAISED, 0.), fade(RAISED, 0.5))
}

fn breadcrumb(app: &App, crumbs: Vec<Crumb>, narrow: bool) -> View {
    let last = crumbs.len() - 1;
    // The first, the parent and the current page always show.
    let middle = if narrow { 1..last.max(2) - 1 } else { 1..1 };
    let mut parts = Vec::new();
    for (at, crumb) in crumbs.iter().enumerate() {
        if middle.contains(&at) {
            if at == middle.start {
                parts.push(separator());
                parts.push(hidden_crumbs(app, crumbs[middle.clone()].to_vec()));
            }
            continue;
        }
        if at > 0 {
            parts.push(separator());
        }
        let label = text(crumb.label.clone()).truncate().max_w(192.);
        parts.push(if at == last {
            label.text_color(rgb(TEXT)).tooltip(crumb.label.clone())
        } else {
            let route = crumb.route.clone();
            plain(crumb.label.clone())
                .min_w(0.)
                .hover(|s| s.text_color(rgb(TEXT)))
                .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
                .child(label)
                .on_click(with!([app] move || app.go(route.clone())))
        });
    }
    row().w_full().min_w(0.).gap(10.).items_center().text_color(rgb(MUTED)).children(parts)
}

fn separator() -> View {
    icon(Icon::ChevronRight, 14., MUTED)
}

fn hidden_crumbs(app: &App, crumbs: Vec<Crumb>) -> View {
    let app = app.clone();
    component(move |cx| {
        let trigger = plain("Afficher le chemin complet")
            .size(20., 20.)
            .shrink_0()
            .items_center()
            .justify_center()
            .rounded(6.)
            .hover(|s| s.text_color(rgb(TEXT)))
            .child(icon_plain(Icon::Ellipsis, 16.));
        let entries = crumbs.into_iter().map(|Crumb { label, route }| {
            menu_item(label.clone())
                .px(8.)
                .py(6.)
                .rounded(6.)
                .hover(|s| s.bg(rgb(RAISED)))
                .child(text(label).truncate())
                .on_click(with!([app] move || app.go(route.clone())))
        });
        let open = cx.state(false);
        let style = opening(cx, &open);
        menu("Chemin", open, trigger)
            .reactive_style(style)
            .max_w(288.)
            .p(4.)
            .rounded(6.)
            .bg(rgb(OVERLAY))
            .border_1()
            .border_color(rgb(BORDER))
            .children(entries.collect::<Vec<_>>())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iptv_core::{Item, SourceType};
    use std::rc::Rc;

    fn labels(route: Route) -> Vec<String> {
        crumbs(&route, Some("Ma TV".into())).into_iter().map(|crumb| crumb.label).collect()
    }

    fn item(kind: Kind, name: &str) -> Item {
        Item {
            source_id: 1,
            kind,
            id: "1".into(),
            name: name.into(),
            image: None,
            number: None,
            added: None,
            rating: None,
            archive_days: 0,
        }
    }

    #[test]
    fn the_crumbs_lead_from_home_to_the_screen() {
        assert_eq!(labels(Route::Home), ["Accueil"]);
        assert_eq!(labels(Route::Source), ["Accueil", "Ma TV"]);
        assert_eq!(labels(Route::Browse(Kind::Live)), ["Accueil", "Chaînes", "Ma TV"]);
        assert_eq!(labels(Route::Search), ["Accueil", "Recherche", "Ma TV"]);
        assert_eq!(labels(Route::Favorites), ["Accueil", "Favoris"]);
        assert_eq!(labels(Route::Settings), ["Accueil", "Réglages"]);
        assert_eq!(labels(Route::AddSource(None)), ["Accueil", "Ajouter une source"]);
        assert_eq!(labels(Route::AddSource(Some(SourceType::M3u))), ["Accueil", "Ajouter une source", "Adresse M3U"]);
    }

    #[test]
    fn a_category_comes_after_its_part() {
        let route = Route::Category { kind: Kind::Series, id: "4".into(), name: "Drames".into() };
        assert_eq!(labels(route), ["Accueil", "Séries", "Ma TV", "Drames"]);
    }

    #[test]
    fn a_title_comes_after_its_part() {
        let crumbs = crumbs(&Route::Title(Rc::new(item(Kind::Movie, "Heat"))), Some("Ma TV".into()));
        assert_eq!(crumbs.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Accueil", "Films", "Ma TV", "Heat"]);
        assert_eq!(crumbs[2].route, Route::Browse(Kind::Movie));
    }

    #[test]
    fn a_channel_comes_after_its_category() {
        let category = Some(("4".to_owned(), "Sport".to_owned()));
        let route = Route::Channel { item: Rc::new(item(Kind::Live, "Une")), category };
        assert_eq!(labels(route), ["Accueil", "Chaînes", "Ma TV", "Sport", "Une"]);
    }
}
