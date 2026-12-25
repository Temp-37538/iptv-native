//! What moves: numbers that reach their target over a few frames. zgx has no
//! transition of its own in Rust.
use crate::{app::Peek, with};
use std::{
    cell::Cell,
    f32::consts::{PI, TAU},
    rc::Rc,
    time::Duration,
};
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent},
    reactive::Signal,
    theme::Themes,
};

#[derive(Clone, Copy)]
pub enum Ease {
    Linear,
    /// Slower at the end.
    Out,
}

impl Ease {
    pub fn at(self, part: f32) -> f32 {
        match self {
            Ease::Linear => part,
            Ease::Out => 1. - (1. - part) * (1. - part),
        }
    }
}

/// A frame that took longer, building a screen, counts for this much: the
/// move goes on from where it was instead of jumping to its end.
pub const LONGEST_STEP: Duration = Duration::from_millis(34);

/// Starts at `from`, then follows `target`, each change taking `length`.
/// Goes there at once where the system asks for less motion.
pub fn follow(
    cx: &mut Context,
    from: f32,
    length: Duration,
    ease: Ease,
    target: impl Fn() -> f32 + 'static,
) -> Signal<f32> {
    let runtime = cx.runtime();
    let value = cx.state(from);
    let (tasks, frames, themes) = (cx.tasks(), cx.frames(), Themes::of(&runtime));
    let turn = Rc::new(Cell::new(0_u64));
    let effect = runtime.effect(with!([value] move || {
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
            let mut before = frames.next().await.time;
            let mut elapsed = Duration::ZERO;
            while turn.get() == mine {
                let now = frames.next().await.time;
                elapsed += (now - before).min(LONGEST_STEP);
                before = now;
                let part = (elapsed.as_secs_f32() / length.as_secs_f32()).min(1.);
                if turn.get() == mine {
                    value.set(from + (to - from) * ease.at(part));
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

/// How long a colour takes to change under the pointer.
pub const QUICK: Duration = Duration::from_millis(150);

/// Keeps in `over` whether the pointer is on the view.
pub fn watch_pointer(over: Signal<bool>) -> impl FnMut(&mut EventContext) {
    move |event| match event.event {
        InputEvent::PointerEnter => {
            over.set(true);
        }
        InputEvent::PointerLeave => {
            over.set(false);
        }
        _ => {}
    }
}

/// From 0 to 1 while `on` holds, then back.
pub fn while_on(cx: &mut Context, length: Duration, ease: Ease, on: &Signal<bool>) -> Signal<f32> {
    let from = if on.get_untracked() { 1. } else { 0. };
    follow(cx, from, length, ease, with!([on] move || if on.get() { 1. } else { 0. }))
}

/// A view whose style goes from `style(0.)` to `style(1.)` under the pointer.
/// It takes the place of any `reactive_style` the view already has.
pub fn on_hover(view: View, style: impl Fn(f32) -> Styles + 'static) -> View {
    component(move |cx| {
        let over = cx.state(false);
        let part = while_on(cx, QUICK, Ease::Out, &over);
        view.on_event(watch_pointer(over)).reactive_style(move || style(part.get()))
    })
}

/// A menu or a dialog that opens: it fades in and grows from 95 %.
pub fn opening(cx: &mut Context, open: &Signal<bool>) -> impl Fn() -> Styles + 'static {
    let part =
        follow(cx, 0., Duration::from_millis(100), Ease::Out, with!([open] move || if open.get() { 1. } else { 0. }));
    move || Styles::new().opacity(part.get()).scale(0.95 + 0.05 * part.get())
}

/// What stands where something loads: it comes slowly, so that a short wait
/// shows nothing, then it pulses.
pub fn pulsing(view: View) -> View {
    component(move |cx| {
        let opacity = cx.state(0.);
        let (frames, still) = (cx.frames(), Themes::of(&cx.runtime()).system_preferences().reduced_motion);
        cx.tasks().spawn(with!([opacity] async move {
            let start = frames.next().await.time;
            loop {
                let time = (frames.next().await.time - start).as_secs_f32();
                let wave = if still { 1. } else { 0.75 + 0.25 * (time * PI).cos() };
                opacity.set(wave * ((time - 0.1) / 0.3).clamp(0., 1.));
                if still && time > 0.4 {
                    break;
                }
            }
        }));
        view.reactive_style(move || Styles::new().opacity(opacity.get()))
    })
}

/// Turns without end, once a second. Stands still where the system asks for
/// less motion.
pub fn spinning(view: View) -> View {
    component(move |cx| {
        let turn = cx.state(0.);
        if !Themes::of(&cx.runtime()).system_preferences().reduced_motion {
            let frames = cx.frames();
            cx.tasks().spawn(with!([turn] async move {
                let start = frames.next().await.time;
                loop {
                    turn.set((frames.next().await.time - start).as_secs_f32().fract());
                }
            }));
        }
        view.reactive_style(move || Styles::new().rotate(turn.get() * TAU))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_starts_and_ends_in_place() {
        for ease in [Ease::Linear, Ease::Out] {
            assert_eq!((ease.at(0.), ease.at(1.)), (0., 1.));
        }
        assert!(Ease::Out.at(0.5) > 0.5);
    }
}
