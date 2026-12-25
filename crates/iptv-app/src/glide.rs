//! Smooth scrolling. zgx moves a view at the speed each notch of the wheel
//! asks for, and at once for a key or an offset set in code: here a view
//! follows the place asked for, picking up speed and slowing down.
use crate::{app::Peek, motion::LONGEST_STEP};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use zgx::{
    compose::{NodeHandle, Tasks, prelude::*},
    frame::FrameClock,
    input::{EventContext, EventPhase, InputEvent, Modifiers, held_modifiers},
    reactive::Signal,
    theme::Themes,
};

/// How fast the way left closes, per second. What the hand scrolls stays
/// close behind it: 95 % of the way in 0.2 s.
const BY_HAND: f32 = 24.;
/// For a longer way nobody holds, 95 % in 0.35 s.
const ON_ITS_OWN: f32 = 14.;
/// The longest way shown, in points. Further than that, the start is skipped
/// rather than every row between built for an instant.
const FARTHEST: f32 = 3000.;

/// A place that goes to another without a jolt (a critically damped spring).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Course {
    at: f32,
    speed: f32,
    to: f32,
    rate: f32,
}

impl Course {
    fn resting(at: f32) -> Self {
        Self { at, speed: 0., to: at, rate: BY_HAND }
    }

    fn towards(self, to: f32, rate: f32) -> Self {
        Self { at: self.at.clamp(to - FARTHEST, to + FARTHEST), to, rate, ..self }
    }

    /// The same way whatever the refresh rate of the screen.
    fn after(self, seconds: f32) -> Self {
        let away = self.at - self.to;
        let pull = self.speed + self.rate * away;
        let left = (-self.rate * seconds).exp();
        let next = Self {
            at: self.to + (away + pull * seconds) * left,
            speed: (self.speed - self.rate * pull * seconds) * left,
            ..self
        };
        if (next.at - next.to).abs() < 0.1 && next.speed.abs() < 5. { Self::resting(self.to) } else { next }
    }

    fn arrived(self) -> bool {
        self.at == self.to
    }
}

/// Scrolls one view.
#[derive(Clone)]
pub struct Glide {
    offset: Signal<f32>,
    view: Rc<RefCell<Option<NodeHandle>>>,
    course: Rc<Cell<Course>>,
    moving: Rc<Cell<bool>>,
    tasks: Tasks,
    frames: FrameClock,
    themes: Rc<Themes>,
    held: Signal<Modifiers>,
}

impl Glide {
    pub fn new(cx: &mut Context, offset: Signal<f32>) -> Self {
        let runtime = cx.runtime();
        Self {
            course: Rc::new(Cell::new(Course::resting(offset.get_untracked()))),
            offset,
            view: Rc::default(),
            moving: Rc::default(),
            tasks: cx.tasks(),
            frames: cx.frames(),
            themes: Themes::of(&runtime),
            held: held_modifiers(&runtime),
        }
    }

    /// `view`, which scrolls down with this offset.
    pub fn down(&self, view: View) -> View {
        self.scrolls(view, |across, down| if down.abs() >= across.abs() { down } else { 0. })
    }

    /// `view`, which scrolls across with this offset.
    pub fn across(&self, view: View) -> View {
        self.scrolls(view, |across, down| if across.abs() > down.abs() { across } else { 0. })
    }

    fn scrolls(&self, view: View, way: fn(f32, f32) -> f32) -> View {
        let (handle, glide) = (self.view.clone(), self.clone());
        view.on_mount(move |view| {
            handle.replace(Some(view.clone()));
        })
        .on_event(move |event: &mut EventContext| {
            let InputEvent::Scroll { delta_x, delta_y, .. } = event.event else { return };
            // Taken by a view inside, or by the zoom of the window.
            if event.phase == EventPhase::Capture
                || event.default_prevented()
                || glide.held.get_untracked().control
                || glide.still()
            {
                return;
            }
            // Where it can go no further, what is around it scrolls.
            if glide.go(way(delta_x, delta_y), BY_HAND) {
                event.prevent_default();
                event.stop_propagation();
            }
        })
    }

    /// Moves by `way` from where it is going.
    pub fn by(&self, way: f32) {
        self.go(way, ON_ITS_OWN);
    }

    /// Goes to `place`, or as near as the view can.
    pub fn to(&self, place: f32) {
        self.go(place - self.course().to, ON_ITS_OWN);
    }

    /// How far the view can scroll, once it shows.
    pub fn range(&self) -> Option<f32> {
        self.view.borrow().as_ref()?.scroll_extent().map(|(_, range)| range)
    }

    /// The system asks for less motion.
    fn still(&self) -> bool {
        self.themes.system_preferences().reduced_motion
    }

    /// Where it is and goes: at rest if something else moved the view, such
    /// as its scrollbar.
    fn course(&self) -> Course {
        let (course, offset) = (self.course.get(), self.offset.get_untracked());
        if course.at == offset { course } else { Course::resting(offset) }
    }

    /// Whether the view moves, or already did that way.
    fn go(&self, way: f32, rate: f32) -> bool {
        let Some(range) = self.range() else { return false };
        let course = self.course();
        let to = (course.to + way).clamp(0., range);
        if way == 0. || (to == course.to && course.arrived()) {
            return false;
        }
        if self.still() {
            self.offset.set(to);
            return true;
        }
        let course = course.towards(to, rate);
        self.show(course);
        if !self.moving.replace(true) {
            let glide = self.clone();
            self.tasks.spawn(async move { glide.run().await });
        }
        true
    }

    fn show(&self, course: Course) {
        self.course.set(course);
        self.offset.set(course.at);
    }

    async fn run(&self) {
        let mut before = None;
        loop {
            let frame = self.frames.next().await;
            let step = before.map_or(frame.interval, |before| frame.time - before).min(LONGEST_STEP);
            before = Some(frame.time);
            let course = self.course();
            if course.arrived() {
                break;
            }
            self.show(course.after(step.as_secs_f32()));
        }
        self.moving.set(false);
    }
}

/// `view`, which scrolls down with `offset`, smoothly.
pub fn smooth(offset: Signal<f32>, view: View) -> View {
    component(move |cx| Glide::new(cx, offset).down(view))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mut course: Course, refresh: f32, seconds: f32) -> Course {
        for _ in 0..(seconds * refresh).round() as u32 {
            course = course.after(1. / refresh);
        }
        course
    }

    #[test]
    fn it_leaves_gently_and_stops_in_place() {
        let start = Course::resting(0.).towards(168., BY_HAND);
        let (first, second) = (start.after(1. / 144.), run(start, 144., 2. / 144.));
        assert!(first.at > 0. && second.at - first.at > first.at);
        let mut before = start;
        for _ in 0..144 {
            let next = before.after(1. / 144.);
            assert!(next.at >= before.at && next.at <= 168.);
            before = next;
        }
        assert!(before.arrived());
    }

    #[test]
    fn it_goes_the_same_way_at_any_refresh_rate() {
        let start = Course::resting(0.).towards(1000., ON_ITS_OWN);
        assert!((run(start, 60., 0.2).at - run(start, 240., 0.2).at).abs() < 0.5);
    }

    #[test]
    fn a_new_place_keeps_the_speed() {
        let going = run(Course::resting(0.).towards(168., BY_HAND), 60., 0.05);
        assert_eq!(going.towards(336., BY_HAND).speed, going.speed);
    }

    #[test]
    fn a_far_place_is_shown_from_nearby() {
        let start = Course::resting(0.).towards(500_000., BY_HAND);
        assert_eq!(start.at, 500_000. - FARTHEST);
        assert!(run(start, 60., 1.).arrived());
    }
}
