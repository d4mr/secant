//! How a chrome part takes a press: when it acts (as the button goes down,
//! or as it comes up over the part), the modifiers held, whether it is in
//! the Tab walk, whether it is a drag source, and its secondary-click menu.
//! Every pressable part in the chrome is built through [`Press`], so they
//! all behave alike.

use std::rc::Rc;

use secant::prelude::*;

/// When a press acts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PressOn {
    /// Armed as the button goes down, acts as it comes up over the part
    /// (and not if the pointer leaves first or the press becomes a drag).
    #[default]
    Release,
    /// Acts as the button goes down (a tab is selected at once), and the
    /// press may still become a drag.
    Down,
}

pub(crate) type PressHandler = Rc<dyn Fn(&mut Act, Modifiers)>;
pub(crate) type MenuHandler = Rc<dyn Fn(&mut Act, Pointer)>;
type Drag = Box<dyn FnOnce(El) -> El>;

/// One part's press: built by the part's builder methods, applied to its
/// root element.
#[derive(Default)]
pub(crate) struct Press {
    pub on: PressOn,
    pub handler: Option<PressHandler>,
    pub menu: Option<MenuHandler>,
    pub drag: Option<Drag>,
    /// What the drag shows in its place (after `drag`).
    pub ghost: Option<Drag>,
    pub focusable: bool,
    /// Focused by a press (any button) though not in the Tab walk.
    pub press_focus: bool,
    /// Whether the press is the part's alone. `false`: handled, but the
    /// host still sees the press as not taken.
    pub claims: bool,
    /// How a menu press answers the host; by default,
    /// a part that acts on the down (Today's rows) leaves it, one that acts
    /// on the release (saved rows, folders) takes it.
    pub menu_press: Option<secant::MenuPress>,
    /// Told the primary button going down (with the keys held), before a
    /// drag can arm: it may turn the drag off for that press
    /// (`act.no_drag()`), as for a ⌘-press that demotes a bound favourite.
    pub down: Option<PressHandler>,
    /// Primary double-click (`clicks == 2`): turns off drag for that press
    /// and invokes the handler on the second press down.
    pub double_click: Option<PressHandler>,
}

impl Press {
    pub fn new(focusable: bool) -> Self {
        Press { focusable, claims: true, ..Press::default() }
    }

    pub fn drag<T: std::any::Any + Clone>(&mut self, payload: T) {
        // Lifting starts a drag afresh, silently (a lift has no tap).
        self.drag = Some(Box::new(move |el: El| el.draggable(payload).on_lift(super::drag::lifted)));
    }

    /// Wire the press onto `el`.
    pub fn apply(self, mut el: El) -> El {
        if self.focusable {
            el = el.focusable();
        } else if self.press_focus {
            el = el.focus_on_press();
        }
        let early = self.down;
        let dbl = self.double_click;
        if let Some(drag) = self.drag {
            el = drag(el);
            if let Some(ghost) = self.ghost {
                el = ghost(el);
            }
        }
        if let Some(menu) = self.menu {
            let answer = self.menu_press.unwrap_or(match self.on {
                PressOn::Down => secant::MenuPress::Through,
                PressOn::Release => secant::MenuPress::Taken,
            });
            el = el.on_context_menu(move |act, p| menu(act, p)).menu_press(answer);
        }
        let Some(handler) = self.handler else {
            return if early.is_some() || dbl.is_some() {
                el.on_pointer_down(move |act, p| {
                    if p.button == Button::Primary && !p.modifiers.ctrl {
                        if let Some(early) = &early {
                            early(act, p.modifiers);
                        }
                        if p.clicks == 2
                            && let Some(dbl) = &dbl
                        {
                            act.no_drag();
                            dbl(act, p.modifiers);
                        }
                    }
                })
            } else {
                el
            };
        };
        let claims = self.claims;
        match self.on {
            PressOn::Release => {
                let press = move |act: &mut Act| {
                    let held = act.modifiers();
                    handler(act, held)
                };
                el = if claims { el.on_press(press) } else { el.on_press_through(press) };
                if early.is_some() || dbl.is_some() {
                    el = el.on_pointer_down(move |act, p| {
                        if p.button == Button::Primary && !p.modifiers.ctrl {
                            if let Some(early) = &early {
                                early(act, p.modifiers);
                            }
                            if p.clicks == 2
                                && let Some(dbl) = &dbl
                            {
                                act.no_drag();
                                dbl(act, p.modifiers);
                            }
                        }
                    });
                }
            }
            PressOn::Down => {
                let down = handler.clone();
                el = el
                    .on_pointer_down(move |act, p| {
                        if p.button == Button::Primary && !p.modifiers.ctrl {
                            if let Some(early) = &early {
                                early(act, p.modifiers);
                            }
                            if p.clicks == 2
                                && let Some(dbl) = &dbl
                            {
                                act.no_drag();
                                dbl(act, p.modifiers);
                            } else {
                                down(act, p.modifiers);
                            }
                        }
                    });
                // From the keyboard (Enter or Space on the focused row) or
                // assistive technology, as a press. A pointer's release,
                // which also arrives as a press, was handled going down.
                let keys = move |act: &mut Act| {
                    if !act.by_pointer() {
                        handler(act, Modifiers::NONE);
                    }
                };
                // Claiming, the release is the row's; otherwise it passes
                // through to the host.
                el = if claims { el.on_press(keys) } else { el.on_press_through(keys) };
            }
        }
        el
    }
}

/// A builder method set every pressable chrome part shares.
macro_rules! press_methods {
    () => {
        /// Act as the button goes down ([`PressOn::Down`]) or comes up
        /// over the part ([`PressOn::Release`], the default).
        pub fn press_on(mut self, on: $crate::chrome::PressOn) -> Self {
            self.press.on = on;
            self
        }

        /// Called with the modifiers held (cmd-click opens in the
        /// background).
        pub fn on_press(mut self, handler: impl Fn(&mut secant::Act, secant::Modifiers) + 'static) -> Self {
            self.press.handler = Some(std::rc::Rc::new(handler));
            self
        }

        /// Called on a primary double-click (`clicks == 2`).
        pub fn on_double_click(mut self, handler: impl Fn(&mut secant::Act, secant::Modifiers) + 'static) -> Self {
            self.press.double_click = Some(std::rc::Rc::new(handler));
            self
        }

        /// A secondary click (or control-click): show a menu at the point.
        pub fn on_context_menu(mut self, handler: impl Fn(&mut secant::Act, secant::Pointer) + 'static) -> Self {
            self.press.menu = Some(std::rc::Rc::new(handler));
            self
        }

        /// Whether Tab reaches it.
        pub fn focusable(mut self, focusable: bool) -> Self {
            self.press.focusable = focusable;
            self
        }

        /// Whether a press on it (with any button) focuses it when Tab
        /// does not reach it.
        pub fn focus_on_press(mut self, on: bool) -> Self {
            self.press.press_focus = on;
            self
        }

        /// A drag source: past the drag threshold, a press carries
        /// `payload` to drop targets that take a `T` (a section's or a
        /// folder's `on_drop::<T>`). Until then it is an ordinary press.
        pub fn drag<T: std::any::Any + Clone>(mut self, payload: T) -> Self {
            self.press.drag(payload);
            self
        }

        /// `false`: the press is handled but the host still sees it as not
        /// taken (it may also move the window, say).
        pub fn claims(mut self, claims: bool) -> Self {
            self.press.claims = claims;
            self
        }

        /// How a menu press answers the host. By default left
        /// to the host on a part that acts on the down (Today's rows),
        /// taken on one that acts on the release (saved rows, folders).
        pub fn menu_press(mut self, answer: secant::MenuPress) -> Self {
            self.press.menu_press = Some(answer);
            self
        }
    };
}
pub(crate) use press_methods;

/// A drop target over a list of rows: given a row's element and its index
/// (or the list's own element and its row count, `whole`), and the lifted
/// row's index if it is this list's (its two slots are one hole, the
/// drag's home), hands back the element taking drops, reporting the slot
/// the drop lands in (before the row over its top half, after it over the
/// rest; the end, over the list past its rows). While a drag is over it,
/// that slot's room opens.
pub(crate) type Slots = Rc<dyn Fn(El, usize, bool, Option<usize>) -> El>;

/// Half a row: over a row's top this far, a drop goes before it.
const HALF_ROW: f32 = super::spacing::ROW_HEIGHT / 2.0;

/// Drops of `T` onto the row list `list`, reported as
/// `handler(act, payload, slot)`.
pub(crate) fn slots<T: std::any::Any + Clone>(list: &str, handler: impl Fn(&mut Act, T, usize) + 'static) -> Slots {
    use super::drag::DropAim;
    let handler = Rc::new(handler);
    let list: Rc<str> = list.into();
    Rc::new(move |el: El, i: usize, whole: bool, home: Option<usize>| {
        let handler = handler.clone();
        // The lifted row's index, as the list last built; this row's own,
        // when it is the lifted one (a drag's first events come before the
        // list builds with it lifted).
        let key = if whole { None } else { el.key_name().map(str::to_string) };
        let home = Rc::new(move |act: &Act| home.or_else(|| key.as_deref().filter(|k| act.drag_source().is_some_and(|s| super::drag::is_source(&s, k))).map(|_| i)));
        // The lifted row's two slots are one hole.
        let canon = |home: Option<usize>, slot: usize| match home {
            Some(h) if slot == h + 1 => h,
            _ => slot,
        };
        let (slot_home, drop_home, over_home) = (home.clone(), home.clone(), home);
        // Exactly on the middle is before it; a slot
        // already aimed at from this row holds a few points past the
        // middle. The place the pointer is at (by the point, as the
        // drop's handler hears it), and the hole it aims at.
        let at = list.clone();
        let slot = move |act: &mut Act, p: &Pointer| -> (usize, usize) {
            let home = slot_home(act);
            let canon = |slot| canon(home, slot);
            if whole {
                return (i, canon(i));
            }
            let d = act.read::<super::drag::ChromeDrag>();
            let here = d.under.as_ref().is_some_and(|(l, row)| l == &*at && *row == i);
            let aimed = d.room().filter(|(l, _)| here && *l == &*at).map(|(_, h)| h);
            let middle = match aimed {
                Some(h) if h == canon(i) && h != canon(i + 1) => HALF_ROW + super::drag::HYSTERESIS,
                Some(h) if h == canon(i + 1) && h != canon(i) => HALF_ROW - super::drag::HYSTERESIS,
                _ => HALF_ROW,
            };
            let raw = if p.local.1 <= middle { i } else { i + 1 };
            (raw, canon(raw))
        };
        let slot = Rc::new(slot);
        let (over_list, over_slot) = (list.clone(), slot.clone());
        let at = list.clone();
        el.on_drop::<T>(move |act, payload, p| {
            // Into the room that shows open here: rows can slide under a
            // still pointer without moving the aim. Otherwise (and at its
            // own place, which opens no room), by the point.
            let home = drop_home(act);
            let open = act.read::<super::drag::ChromeDrag>().room().filter(|(l, h)| *l == &*at && Some(*h) != home).map(|(_, s)| s);
            let (to, hole) = open.map_or_else(|| slot(act, &p), |s| (s, s));
            super::drag::landed_on(act, Some(DropAim::Slot { list: at.to_string(), hole }));
            if home == Some(hole)
                && let Some(landing) = &act.read::<super::drag::ChromeDrag>().landing
            {
                // Back where it was: nothing will move; it lands on its
                // own row.
                landing.reflected.set(true);
            }
            handler(act, payload, to)
        })
        .on_drag_over::<T>(move |act, p| {
            let (_, hole) = over_slot(act, &p);
            let home = over_home(act).map(|hole| DropAim::Slot { list: over_list.to_string(), hole });
            super::drag::retarget_from(act, Some(DropAim::Slot { list: over_list.to_string(), hole }), home);
            // The row the pointer is on (its hysteresis is this row's).
            let under = (!whole).then(|| (over_list.to_string(), i));
            if act.read::<super::drag::ChromeDrag>().under != under {
                act.update::<super::drag::ChromeDrag>(|d| d.under = under.clone());
            }
            // Over a row (not a room, a gap or the list), its middle band
            // may become a drop onto it ([`super::RowList::on_drop_onto`]).
            if whole {
                super::drag::clear_middle(act);
            } else {
                super::drag::over_row(act, &over_list, i, p.local.1);
            }
        })
        // A room opening under a still pointer becomes the target with no
        // move to say so: the handoff keeps the aim, and only a pointer
        // move (`over`) changes it.
        .on_drag_enter::<T>(super::drag::keep_aim)
        .on_drag_leave::<T>(super::drag::leave_aim)
    })
}

/// `.focusable()` when `on`.
pub(crate) trait FocusableIf {
    fn focusable_if(self, on: bool) -> Self;
}

impl FocusableIf for El {
    fn focusable_if(self, on: bool) -> El {
        if on { self.focusable() } else { self }
    }
}
