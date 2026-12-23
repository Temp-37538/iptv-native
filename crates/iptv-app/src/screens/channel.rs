//! A channel: its picture in the page, and the others of its category beside
//! it, to go from one to the next.
use super::{cards::content_width, header, parts::*, player, shell::TITLE_BAR};
use crate::{
    app::{App, Key, Load, Peek, key},
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{Item, playback::neighbors};
use std::rc::Rc;
use zgx::{
    compose::{RowAlign, prelude::*},
    input::{InputEvent, Key as Pressed},
    platform::PlatformService,
    reactive::Signal,
};

/// From this window width on, the list is beside the picture.
const SIDE_BY_SIDE: f32 = 1280.;
/// The narrowest the list gets beside the picture.
const LIST_WIDTH: f32 = 320.;
const GAP: f32 = 20.;
/// The page's width up to which the picture grows whatever the height.
const WIDE: f32 = 1600.;
/// What a page has above and below its picture: the header, the channel's
/// name, the buttons and the margins.
const AROUND: f32 = TITLE_BAR + header::HEIGHT + 220.;
/// The buttons above the list, and the line under them.
const LIST_TOP: f32 = 41.;
const ROW: f32 = 44.;
const OVERSCAN: usize = 8;
/// What a row's background goes over on each side of the list.
const BLEED: f32 = 8.;
/// The scrollbar's room, past the rows.
const BAR: f32 = 10.;

type Channels = Signal<Vec<Rc<Item>>>;
type WithLink = Rc<dyn Fn(&App, &str)>;

pub fn screen(app: &App, first: Rc<Item>, category: Option<String>, cx: &mut Context) -> View {
    let current = with!([app, first] move || app.channel.get().unwrap_or_else(|| first.clone()));
    let answer = app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            let (source, id, category) = (first.source_id, first.id.clone(), category.clone());
            move |engine: &iptv_core::Engine| engine.channels_beside(source, &id, category.as_deref())
        }),
    );
    let channels: Channels = cx.state(Vec::new());
    let effect = app.runtime.effect(with!([channels] move || {
        // Kept while the answer to a change comes: the list does not blink.
        if let Load::Ready(answer) = answer.get() {
            channels.set(answer.iter().cloned().map(Rc::new).collect());
        }
    }));
    cx.retain(effect);

    let heading = switch(current, with!([app] move |item, _| title(&app, &item)));
    // The picture is here, unless it is over the whole window.
    let screen = switch(
        with!([app] move || app.plays_in_page() && !app.playback.fullscreen.get()),
        with!([app] move |here, cx| if here { player::in_page(&app, cx) } else { div().bg(rgb(player::BLACK)) }),
    );
    let screen = screen.rounded(8.).overflow_hidden().border_1().border_color(fade(BORDER, 0.6));
    let screen = screen.reactive_style(with!([app] move || {
        let (width, height) = picture_size(&app);
        Styles::new().w(width).h(height)
    }));
    let buttons = switch(
        with!([app] move || app.channel.get()),
        with!([app] move |item, cx| match item {
            Some(item) => row().gap(8.).child(share_buttons(&app, &key(&item), cx)).child(list_buttons(&app, &item)),
            None => div(),
        }),
    );
    let left = column().gap(GAP).items_stretch().child(screen).child(row().w_full().justify_end().child(buttons));
    let list = switcher(app, &channels, cx);
    let body = div().gap(GAP).items_start().child(left.shrink_0()).child(list.shrink_0()).reactive_style(with!(
        [app] move || match is_wide(&app) {
            true => Styles::new().flex_row(),
            false => Styles::new().flex_col(),
        }
    ));
    let content = column().gap(GAP).items_stretch().child(heading).child(body);
    page(cx.state(0.), content).on_document_event(with!([app, channels] move |event| {
        let InputEvent::KeyDown { key: Pressed::Character(typed), modifiers, repeat: false } = event else { return };
        if modifiers.alt || modifiers.control || modifiers.meta || app.editing.with_untracked(Option::is_some) {
            return;
        }
        match typed.to_lowercase().as_str() {
            "p" => zap(&app, &channels, Way::Previous),
            "n" => zap(&app, &channels, Way::Next),
            _ => {}
        }
    }))
}

/// The channel elsewhere: its address copied, or handed to the system. That
/// address holds the account, so it is read on a click and never shown.
fn share_buttons(app: &App, (source, _, id): &Key, cx: &mut Context) -> View {
    let platform = cx.service::<PlatformService>();
    let link = |then: WithLink| {
        let (app, source, id) = (app.clone(), *source, id.clone());
        move || {
            let (id, then) = (id.clone(), then.clone());
            app.act(move |engine| engine.channel_link(source, &id), move |app, link| then(app, link.reveal()));
        }
    };
    let copied = cx.state(false);
    let copy = link(Rc::new(with!([platform, copied] move |app: &App, link: &str| {
        if !platform.0.set_clipboard_text(link.to_owned()) {
            return app.warn("Something went wrong", "Could not copy the stream link.".into());
        }
        copied.set(true);
        app.tasks.spawn(with!([copied] async move {
            zgx::timer::sleep(std::time::Duration::from_millis(1500)).await;
            copied.set(false);
        }));
    })));
    let open = link(Rc::new(move |app: &App, link: &str| {
        if !platform.0.open_url(link) {
            app.warn("Something went wrong", "No program could open this channel.".into());
        }
    }));
    let copy = switch(
        move || copied.get(),
        move |copied, _| {
            let (symbol, label) = match copied {
                true => (Icon::ClipboardCheck, "Copied"),
                false => (Icon::Clipboard, "Copy link to read in another player"),
            };
            small(label).child(icon_plain(symbol, 16.)).on_click(copy.clone()).tooltip(label)
        },
    );
    let label = "Read the content in another player";
    row()
        .gap(8.)
        .child(copy)
        .child(small(label).child(icon_plain(Icon::ExternalLink, 16.)).on_click(open).tooltip(label))
}

fn is_wide(app: &App) -> bool {
    app.viewport.get().0 >= SIDE_BY_SIDE
}

/// How wide the picture is beside the list, in a page of `content` by a window
/// of `height`: as large as shows whole, the list taking what is left.
fn beside_list(content: f32, height: f32) -> f32 {
    let whole = (height - AROUND) * 16. / 9.;
    let room = content - LIST_WIDTH - GAP;
    whole.max(WIDE - LIST_WIDTH - GAP).min(room).round()
}

fn picture_size(app: &App) -> (f32, f32) {
    let content = content_width(app);
    let width = if is_wide(app) { beside_list(content, app.viewport.get().1) } else { content };
    (width, (width * 0.5625).round())
}

/// What the picture leaves beside it, or as wide as it when below.
fn list_width(app: &App) -> f32 {
    let (picture, content) = (picture_size(app).0, content_width(app));
    if is_wide(app) { content - picture - GAP } else { picture }
}

fn title(app: &App, item: &Rc<Item>) -> View {
    let logo = picture(app, item.image.as_deref(), ObjectFit::Contain, (56., 56.), 0., || {
        row().items_center().justify_center().child(icon(Icon::Radio, 24., FAINT))
    });
    let number = item.number.filter(|number| *number > 0).map(|number| format!("Channel {number}"));
    row().w_full().gap(16.).items_center().child(logo).child(
        column()
            .flex_grow(1.)
            .flex_basis(0.)
            .min_w(0.)
            .gap(8.)
            .items_stretch()
            .child(page_title(item.name.clone()))
            .when_some(number, |view, number| view.child(muted(number, 14.))),
    )
}

#[derive(Clone, Copy)]
enum Way {
    Previous,
    Next,
}

fn place(app: &App, channels: &[Rc<Item>]) -> Option<usize> {
    app.channel.with(|now| now.as_ref().and_then(|now| channels.iter().position(|item| item.id == now.id)))
}

/// The list wraps around, like a remote.
fn zap(app: &App, channels: &Channels, way: Way) {
    let Some(now) = app.channel.get_untracked() else { return };
    let next = channels.with_untracked(|channels| {
        neighbors(channels, |item| item.id == now.id).map(|(previous, next)| match way {
            Way::Previous => previous.clone(),
            Way::Next => next.clone(),
        })
    });
    if let Some(next) = next {
        app.watch_channel(next);
    }
}

fn switcher(app: &App, channels: &Channels, cx: &mut Context) -> View {
    let step = |way: Way| {
        let (label, hint) = match way {
            Way::Previous => ("Previous", "Previous channel (P)"),
            Way::Next => ("Next", "Next channel (N)"),
        };
        let arrow = |symbol: Icon| icon_plain(symbol, 16.);
        let button = plain(hint)
            .h(32.)
            .px(10.)
            .gap(6.)
            .rounded(6.)
            .items_center()
            .text_color(rgb(MUTED))
            .hover(|s| s.bg(fade(RAISED, 0.5)).text_color(rgb(TEXT)))
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Inside));
        let name = text(label).text_size(14.).font_weight(500);
        match way {
            Way::Previous => button.child(arrow(Icon::ChevronLeft)).child(name),
            Way::Next => button.child(name).child(arrow(Icon::ChevronRight)),
        }
        .on_click(with!([app, channels] move || zap(&app, &channels, way)))
        .tooltip(hint)
    };
    let count = text_signal(with!([app, channels] move || {
        channels.with(|channels| {
            place(&app, channels).map_or(String::new(), |at| format!("{} of {}", at + 1, channels.len()))
        })
    }));
    let count = count.text_size(12.).text_color(rgb(MUTED)).font_features(FontFeatures::new([(*b"tnum", 1)]));
    let top = row()
        .w_full()
        .pb(8.)
        .items_center()
        .justify_between()
        .child(step(Way::Previous))
        .child(count)
        .child(step(Way::Next));

    let rows = virtual_list(
        cx.state(0.),
        ROW,
        OVERSCAN,
        with!([channels] move || channels.with(Vec::len)),
        with!([channels] move |at| channels.with(|channels| channels[at].id.clone())),
        with!([app, channels] move |at: Signal<usize>, _, _| {
            let item = channels.with_untracked(|channels| channels[at.get_untracked()].clone());
            line(&app, item)
        }),
    );
    let rows = rows
        .scrollbar_style(edge_bar())
        .ml(-BLEED)
        .reactive_style(with!([app, channels] move || {
            // Beside a large picture, the list ends where it does.
            let highest = match is_wide(&app) {
                true => (app.viewport.get().1 * 0.7).min(640.).max(picture_size(&app).1 - LIST_TOP),
                false => 384.,
            };
            Styles::new()
                .w(list_width(&app) + 2. * BLEED + BAR)
                .h((channels.with(Vec::len) as f32 * ROW).min(highest))
        }))
        // The channel that plays comes to the middle.
        .on_mount(with!([app, channels] move |list| {
            let (tasks, node) = (app.tasks.clone(), list.clone());
            let effect = app.runtime.effect(with!([app] move || {
                let Some(at) = channels.with(|channels| place(&app, channels)) else { return };
                let node = node.clone();
                // Once the list has its rows and its height.
                tasks.spawn(async move {
                    zgx::timer::sleep(std::time::Duration::from_millis(30)).await;
                    node.scroll_to_row(at, RowAlign::Center);
                });
            }));
            list.retain(effect);
        }));
    column().items_stretch().child(top).child(divider()).child(rows).reactive_style(with!([app, channels] move || {
        let styles = Styles::new().w(list_width(&app));
        if channels.with(Vec::is_empty) { styles.invisible() } else { styles.visible() }
    }))
}

fn line(app: &App, item: Rc<Item>) -> View {
    let playing = with!([app, item] move || {
        app.channel.with(|now| now.as_ref().is_some_and(|now| now.id == item.id))
    });
    let app = app.clone();
    let number = item.number.filter(|number| *number > 0);
    switch(playing, move |playing, _| {
        let logo = picture(&app, item.image.as_deref(), ObjectFit::Contain, (28., 28.), 0., || {
            row().items_center().justify_center().child(icon(Icon::Radio, 16., FAINT))
        });
        let logo = row().size(32., 32.).rounded(4.).bg(fade(RAISED, 0.6)).items_center().justify_center().child(logo);
        let name = text(item.name.clone()).text_size(14.).line_height(18.).truncate();
        let names = column().flex_grow(1.).flex_basis(0.).min_w(0.).items_stretch();
        let names = match playing {
            true => names.child(name.font_weight(600)).child(muted("Now playing", 12.).line_height(15.)),
            false => names.child(name),
        };
        plain(item.name.clone())
            .w_full()
            .h(ROW)
            .px(BLEED)
            .gap(12.)
            .items_center()
            .text_color(if playing { rgb(TEXT) } else { fade(TEXT, 0.85) })
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Inside))
            .when(playing, |view| view.bg(rgb(RAISED)))
            .when(!playing, |view| view.hover(|s| s.bg(fade(RAISED, 0.5)).text_color(rgb(TEXT))))
            .child(logo.shrink_0())
            .child(names)
            .when_some(number, |view, number| view.child(muted(number.to_string(), 12.).shrink_0()))
            .on_click(with!([app, item] move || app.watch_channel(item.clone())))
    })
    .w_full()
    .pr(BAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_takes_what_the_picture_leaves() {
        let list = |content, height| content - beside_list(content, height) - GAP;
        // 1280x820, the sidebar open.
        assert_eq!(list(944., 820.), LIST_WIDTH);
        // 2560x1400, the sidebar folded then open: the picture shows whole.
        for content in [2432., 2224.] {
            let picture = beside_list(content, 1400.);
            assert!(picture * 0.5625 + AROUND <= 1401. && list(content, 1400.) >= LIST_WIDTH, "{content}");
        }
        // Wide and low: the picture is no smaller than on a page of 1600.
        assert_eq!(beside_list(2432., 800.), 1260.);
    }
}
