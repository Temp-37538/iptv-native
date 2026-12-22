//! What moves: numbers that reach their target over a few frames. zgx has no
//! transition of its own in Rust.
use crate::{app::Peek, with};
use std::{cell::Cell, rc::Rc, time::Duration};
use zgx::{compose::Context, reactive::Signal, theme::Themes};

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
            let start = frames.next().await.time;
            while turn.get() == mine {
                let elapsed = frames.next().await.time - start;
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
