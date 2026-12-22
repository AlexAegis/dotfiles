use rune::{PointerButton, Tx, time::Instant};
use std::collections::VecDeque;

#[cfg(feature = "desktop")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Contact {
    Mouse(PointerButton),
    Touch(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Press {
    touch: bool,
    at: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Release {
    Accept,
    Refuse,
    Recover,
}

#[derive(Default)]
struct NativeButtons {
    #[cfg(feature = "desktop")]
    down: Vec<Contact>,
    #[cfg(feature = "desktop")]
    last: Option<Instant>,
    #[cfg(feature = "desktop")]
    polled: bool,
    primary: Option<Press>,
    clicks: VecDeque<(Press, Instant)>,
    recovered: Vec<Instant>,
}

impl NativeButtons {
    #[cfg(feature = "desktop")]
    fn transition(&mut self, contact: Contact, phase: rune::TouchPhase, at: Option<Instant>) {
        use rune::TouchPhase::{Cancelled, Ended, Moved, Started};
        if std::mem::take(&mut self.polled) {
            self.clicks.clear();
            self.recovered.clear();
        }
        let fresh = at.is_some() && at > self.last;
        if fresh {
            self.last = at;
        } else {
            self.primary = None;
            self.clicks.clear();
        }
        match phase {
            Started => {
                let primary = matches!(
                    contact,
                    Contact::Mouse(PointerButton::Primary) | Contact::Touch(_)
                );
                self.primary = at
                    .filter(|_| fresh && primary && self.down.is_empty())
                    .map(|at| Press {
                        touch: matches!(contact, Contact::Touch(_)),
                        at,
                    });
                if !self.down.contains(&contact) {
                    self.down.push(contact);
                }
            }
            Ended | Cancelled => {
                let press = self.primary.take();
                if self.down == [contact]
                    && let Some(press) = press
                    && phase == Ended
                    && let Some(end) = at
                {
                    self.clicks.push_back((press, end));
                }
                self.down.retain(|b| *b != contact);
            }
            Moved => {}
        }
    }

    fn observe(&mut self, at: Instant, touch: bool) -> Option<Press> {
        while self.clicks.front().is_some_and(|(press, _)| press.at < at) {
            self.clicks.pop_front();
        }
        self.clicks
            .front()
            .map(|(p, _)| *p)
            .or(self.primary)
            .filter(|p| p.at == at && p.touch == touch)
    }
}

enum Observed {
    Direct { touch: bool },
    Native(Press),
}

#[derive(Default)]
pub struct Buttons {
    native: Option<NativeButtons>,
    observed: Option<Observed>,
    missing: Vec<PointerButton>,
    #[cfg(feature = "desktop")]
    instructions_changed: bool,
}

impl Buttons {
    #[cfg(feature = "desktop")]
    pub fn native() -> Self {
        Self {
            native: Some(NativeButtons::default()),
            ..Self::default()
        }
    }

    #[cfg(feature = "desktop")]
    fn mark_missing_mouse(&mut self) -> bool {
        let Some(native) = &self.native else {
            return false;
        };
        let mut changed = false;
        for contact in &native.down {
            if let Contact::Mouse(button) = contact
                && !self.missing.contains(button)
            {
                self.missing.push(*button);
                changed = true;
            }
        }
        self.instructions_changed |= changed;
        changed
    }

    #[cfg(feature = "desktop")]
    pub fn touch(&mut self, id: u64, phase: rune::TouchPhase, tx: &mut Tx) {
        use rune::TouchPhase::{Moved, Started};
        if phase == Moved {
            return;
        }
        self.native
            .get_or_insert_default()
            .transition(Contact::Touch(id), phase, tx.input_time());
        if self.mark_missing_mouse() {
            tx.request_poll();
        }
        if phase != Started
            && !self.missing.is_empty()
            && let Some(at) = tx.input_time()
            && let Some(native) = &mut self.native
        {
            native.recovered.push(at);
        }
    }

    #[cfg(feature = "desktop")]
    pub fn poll(&mut self) {
        if let Some(native) = &mut self.native {
            native.polled = true;
        }
    }

    #[cfg(feature = "desktop")]
    pub fn transition(&mut self, button: PointerButton, pressed: bool, tx: &mut Tx) {
        use rune::TouchPhase::{Ended, Started};
        let had_missing = !self.missing.is_empty();
        let native = self.native.get_or_insert_default();
        native.transition(
            Contact::Mouse(button),
            if pressed { Started } else { Ended },
            tx.input_time(),
        );
        if !pressed && let Some(index) = self.missing.iter().position(|b| *b == button) {
            self.missing.remove(index);
            self.instructions_changed = true;
            tx.request_poll();
        }
        if !pressed
            && had_missing
            && let Some(at) = tx.input_time()
        {
            native.recovered.push(at);
        }
    }

    pub fn observe(&mut self, touch: bool, tx: &Tx) -> bool {
        self.observed = match &mut self.native {
            None => Some(Observed::Direct { touch }),
            Some(native) => tx
                .input_time()
                .and_then(|at| native.observe(at, touch))
                .map(Observed::Native),
        };
        self.observed.is_some()
    }

    pub fn release(&mut self, tx: &Tx) -> Release {
        match (self.observed.take(), &mut self.native) {
            (Some(Observed::Direct { touch }), None) if touch == tx.touch_tap() => Release::Accept,
            (observed, Some(native)) => {
                if let Some(Observed::Native(start)) = observed
                    && start.touch == tx.touch_tap()
                    && native
                        .clicks
                        .pop_front_if(|pair| pair.0 == start && Some(pair.1) == tx.input_time())
                        .is_some()
                {
                    Release::Accept
                } else if !self.missing.is_empty()
                    || tx
                        .input_time()
                        .is_some_and(|at| native.recovered.contains(&at))
                {
                    Release::Recover
                } else {
                    Release::Refuse
                }
            }
            _ => Release::Refuse,
        }
    }

    #[cfg(feature = "desktop")]
    pub fn lost_focus(&mut self) -> bool {
        let Some(native) = &mut self.native else {
            return false;
        };
        native.primary = None;
        native
            .down
            .retain(|contact| matches!(contact, Contact::Mouse(_)));
        self.mark_missing_mouse()
    }

    #[cfg(feature = "desktop")]
    pub fn take_instructions_changed(&mut self) -> bool {
        std::mem::take(&mut self.instructions_changed)
    }

    pub fn instructions(&self) -> Option<String> {
        match self.missing.as_slice() {
            [] => None,
            [button] => Some(format!("Release {button:?} or click it here to resume")),
            buttons => {
                let names = buttons.iter().map(|b| format!("{b:?}")).collect::<Vec<_>>();
                Some(format!(
                    "Release {} or click them here to resume",
                    names.join(", ")
                ))
            }
        }
    }
}

#[cfg(all(test, feature = "desktop"))]
mod tests {
    use super::*;
    use rune::{App, AppSpec, Env, PointerEvent, Tx, el};
    use std::time::Duration;

    #[test]
    fn should_discard_unused_releases_at_the_next_input_batch() {
        use rune::TouchPhase::{Ended, Started};
        let mut buttons = Buttons::native();
        let start = Instant::now();
        let primary = Contact::Mouse(PointerButton::Primary);
        for i in 0..4 {
            let native = buttons.native.as_mut().unwrap();
            let at = start + Duration::from_millis(i * 2);
            native.transition(primary, Started, Some(at));
            assert!(native.clicks.is_empty());
            native.transition(primary, Ended, Some(at + Duration::from_millis(1)));
            buttons.poll();
            assert_eq!(buttons.native.as_ref().unwrap().clicks.len(), 1);
        }
    }

    #[derive(Default)]
    struct Probe {
        buttons: Buttons,
        armed: bool,
        releases: Vec<bool>,
    }

    #[test]
    fn should_cancel_only_the_overlapping_gesture_in_dispatch_order() {
        use PointerButton::{Primary, Secondary};
        for step in [0.016, 0.1] {
            let size = (240.0, 120.0);
            let spec = AppSpec::without_init("Buttons", size, |_: &Probe, _| {
                el().w_full()
                    .h_full()
                    .on_any_press(
                        |probe: &mut Probe,
                         button: PointerButton,
                         point: PointerEvent,
                         tx: &mut Tx| {
                            probe.armed =
                                button == Primary && probe.buttons.observe(point.touch(), tx);
                        },
                    )
                    .on_press(|probe: &mut Probe, tx: &mut Tx| {
                        probe.releases.push(
                            probe.buttons.release(tx) == Release::Accept
                                && std::mem::take(&mut probe.armed),
                        );
                    })
            });
            let mut rt = App::new(spec)
                .with_state(Probe::default())
                .headless_runtime(size, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.update(|_, tx| tx.wake_after(Duration::from_millis(50)));
            rt.frame(0.016);
            for (button, pressed) in [
                (Primary, true),
                (Primary, false),
                (Primary, true),
                (Secondary, true),
                (Secondary, false),
                (Primary, false),
                (Primary, true),
                (Primary, false),
            ] {
                let _input = rune_core::input_scope::time::arrived_now();
                rt.update_if(|probe, tx| {
                    probe.buttons.transition(button, pressed, tx);
                    false
                });
                match (button, pressed) {
                    (Primary, true) => rt.pointer_down(40.0, 40.0),
                    (Primary, false) => rt.pointer_up(40.0, 40.0),
                    (Secondary, true) => rt.secondary_down(40.0, 40.0),
                    (Secondary, false) => rt.secondary_up(40.0, 40.0),
                    _ => unreachable!(),
                }
            }
            rt.frame(step);
            assert_eq!(rt.state.releases, [true, false, true], "{step}");
        }
    }
}
