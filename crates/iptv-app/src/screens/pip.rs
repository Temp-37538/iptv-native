//! Picture in picture: what plays goes to a small window over every other,
//! and its page says so. The same playback, drawn elsewhere: the provider sees
//! a single stream.
use super::player::{self, BLACK, WHITE, round, shade};
use crate::{
    app::{App, Peek, Route},
    playback::Stage,
    ui::{rgb, *},
    video, with,
};
use zgx::{compose::prelude::*, input::InputEvent};
use zgx_desktop::{Titlebar, WindowBounds, WindowContext, WindowLevel, WindowOptions};

const SIZE: (f64, f64) = (480., 270.);
const SMALLEST: (f64, f64) = (320., 180.);
/// From the right and the bottom of the screen: over Windows' taskbar.
const MARGINS: (f64, f64) = (24., 72.);

/// The bottom right corner of a screen, in its pixels.
fn corner(position: (i32, i32), size: (u32, u32), scale: f64) -> WindowBounds {
    let pixels = |points: f64| (points * scale).round() as i32;
    let (width, height) = (pixels(SIZE.0), pixels(SIZE.1));
    WindowBounds::new(width as u32, height as u32).at(
        position.0 + size.0 as i32 - width - pixels(MARGINS.0),
        position.1 + size.1 as i32 - height - pixels(MARGINS.1),
    )
}

impl App {
    /// What plays leaves its page for the small window.
    pub fn open_pip(&self) {
        let playback = &self.playback;
        if playback.pip.get_untracked() || playback.playing.with_untracked(Option::is_none) {
            return;
        }
        playback.set_fullscreen(false);
        playback.pip_page.replace(Some(self.left()));
        let info = &playback.window_info;
        let screen = info.current_display.get_untracked().unwrap_or_default();
        let bounds = info.displays.with_untracked(|displays| {
            displays.get(screen).map(|display| corner(display.position, display.size, display.scale_factor))
        });
        let options = WindowOptions {
            title: "IPTV, picture in picture".into(),
            width: SIZE.0,
            height: SIZE.1,
            min_size: Some(SMALLEST),
            titlebar: Titlebar::Hidden,
            level: WindowLevel::AlwaysOnTop,
            bounds,
            // Where it was last left, over `bounds`.
            frame_autosave: Some("pip".into()),
            ..Default::default()
        };
        let app = self.clone();
        let window = playback.windows.open(options, move |cx| {
            // Closed by the system: Alt + F4, or the taskbar.
            cx.on_close_requested(with!([app] move || {
                app.close_player();
                true
            }));
            let view = window(&app, cx);
            cx.render(view);
        });
        playback.pip_window.replace(Some(window));
        playback.pip.set(true);
    }

    /// Before the page `next` shows. What is in the small window stays there,
    /// unless a channel is about to start in its own page.
    pub fn keep_pip(&self, next: &Route) {
        if !self.playback.pip.get_untracked() {
            return;
        }
        let here = self.left();
        if matches!(&here, Route::Title(item) | Route::Channel { item, .. } if self.plays(item)) {
            // Another channel may have been chosen since.
            self.playback.pip_page.replace(Some(here));
        }
        if matches!(next, Route::Channel { item, .. } if !self.plays(item)) {
            self.end_pip();
        }
    }

    /// Back in its page, which shows again.
    pub fn leave_pip(&self) {
        let page = self.playback.pip_page.borrow().clone();
        let here = matches!(self.left(), Route::Title(item) | Route::Channel { item, .. } if self.plays(&item));
        if let (false, Some(page)) = (here, page) {
            self.go(page);
        }
        self.end_pip();
        self.title_asked.update(|asked| *asked += 1);
        self.playback.window.set_minimized(false);
        self.playback.window.request_focus();
    }

    /// Without the small window. What plays goes on.
    pub fn end_pip(&self) {
        let window = self.playback.pip_window.take();
        if let Some(window) = window {
            window.close();
        }
        self.playback.pip_page.take();
        self.playback.pip.set(false);
    }
}

fn window(app: &App, cx: &WindowContext) -> View {
    let over = cx.ui.signal(false);
    // As in the page: the controls stay while nothing moves.
    let shown = with!([app, over] move || {
        over.get() || app.playback.paused.get() || app.playback.stage.get() != Stage::Playing
    });
    let play = switch(
        with!([app] move || app.playback.paused.get()),
        with!([app] move |paused, _| {
            let (symbol, label) = if paused { (Icon::Play, "Play") } else { (Icon::Pause, "Pause") };
            round(symbol, label).size(44., 44.).rounded(22.).bg(fade(BLACK, 0.6)).hover(|s| s.bg(fade(BLACK, 0.8))).on_click(with!([app] move || app.toggle_play()))
        }),
    );
    // What `message` shows takes the same place.
    let play = play.reactive_style(with!([app] move || match app.playback.stage.get() {
        Stage::Playing if !app.playback.waiting.get() => Styles::new().visible(),
        _ => Styles::new().invisible(),
    }));
    let back = round(Icon::Pip, "Back to the page").w(32.).on_click(with!([app] move || app.leave_pip()));
    let close = round(Icon::X, "Close").w(32.).on_click(with!([app] move || app.close_player()));
    let name = with!([app] move || {
        app.playback.playing.with(|playing| playing.as_ref().map(|p| p.name.clone()).unwrap_or_default())
    });
    let name = text_signal(name).text_size(13.).font_weight(500).truncate().flex_grow(1.).flex_basis(0.).min_w(0.);
    let top = row()
        .absolute()
        .left(0.)
        .top(0.)
        .w_full()
        .px(10.)
        .pt(10.)
        .pb(20.)
        .gap(8.)
        .items_center()
        .bg_gradient(player::DOWN, shade(true))
        .child(name)
        .child(back)
        .child(close);
    let middle = column().absolute().left(0.).top(0.).w_full().h_full().items_center().justify_center().child(play);
    // The keyboard stays with the window.
    let fades = |view: View| {
        view.focus_on_press(false).reactive_style(with!([shown] move || match shown() {
            true => Styles::new().visible(),
            false => Styles::new().invisible(),
        }))
    };
    let view = overlay()
        .relative()
        .w_full()
        .h_full()
        .bg(rgb(BLACK))
        .text_color(rgb(WHITE))
        .font_family(SANS)
        .overflow_hidden()
        .window_drag()
        .child(video::view(app).w_full().h_full())
        .child(fades(middle))
        .child(player::message(app))
        .child(fades(top));
    view.on_event(move |event| match event.event {
        InputEvent::PointerEnter => {
            over.set(true);
        }
        InputEvent::PointerLeave => {
            over.set(false);
        }
        _ => {}
    })
    .focusable(true)
    .focus(|s| s.stroke(0., rgba(0), StrokeAlign::Inside))
    .on_event(with!([app] move |event| player::shortcuts(&app, event)))
    .on_mount(|view| {
        view.focus_with(false);
    })
}

/// In the page, in place of the picture.
pub fn elsewhere(app: &App) -> View {
    column()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap(12.)
        .bg(rgb(BLACK))
        .text_color(rgb(WHITE))
        .child(icon(Icon::Pip, 28., WHITE))
        .child(text("Playing in picture in picture").text_size(14.))
        .child(player::boxed("Bring it back here").on_click(with!([app] move || app.leave_pip())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_in_the_corner_of_its_screen() {
        assert_eq!(corner((0, 0), (1920, 1080), 1.), WindowBounds::new(480, 270).at(1416, 738));
        // A second screen, on the left and at 150 %.
        assert_eq!(corner((-2560, 0), (2560, 1440), 1.5), WindowBounds::new(720, 405).at(-756, 927));
    }
}
