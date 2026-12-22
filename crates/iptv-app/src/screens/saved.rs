//! The favourites and what to watch later, from every source.
use super::{
    cards::{kind_name, poster_rows},
    search::channels,
};
use crate::{app::App, ui::*, with};
use iptv_core::{Kind, Listed};
use std::rc::Rc;
use zgx::compose::prelude::*;

pub fn screen(app: &App, favorites: bool, cx: &mut Context) -> View {
    let list = app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            move |engine: &iptv_core::Engine| if favorites { engine.favorites() } else { engine.watch_later() }
        }),
    );
    let title = if favorites { "Favoris" } else { "À regarder plus tard" };
    let content = column().gap(28.).items_stretch().child(serif(title, 40.).heading(1)).child(loaded(
        list,
        with!([app] move |list: Rc<Vec<Listed>>, _| {
            if list.is_empty() {
                return match favorites {
                    true => empty(Icon::Heart, "Aucun favori", "Le cœur d'un film, d'une série ou d'une chaîne l'ajoute ici."),
                    false => empty(Icon::Bookmark, "Rien de prévu", "Le marque-page d'un film ou d'une série l'ajoute ici."),
                };
            }
            let parts = [Kind::Live, Kind::Movie, Kind::Series].into_iter().filter_map(|kind| {
                let items: Vec<_> = list
                    .iter()
                    .filter(|entry| entry.item.kind == kind)
                    .map(|entry| (Rc::new(entry.item.clone()), entry.available))
                    .collect();
                if items.is_empty() {
                    return None;
                }
                Some(column().w_full().gap(16.).items_stretch().child(section(kind_name(kind))).child(match kind {
                    Kind::Live => channels(&app, &items.into_iter().map(|(item, _)| item).collect::<Vec<_>>()),
                    _ => poster_rows(&app, items),
                }))
            });
            column().w_full().gap(32.).items_stretch().children(parts.collect::<Vec<_>>())
        }),
    ));
    page(cx.state(0.), content)
}
