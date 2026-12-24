//! Puts off a change made in a form field.
//!
//! Replacing the text of a field first empties it, and a user who clears a field usually
//! goes on typing. Acting on every such moment would remove a key from the file and add it
//! again in another place.

use std::cell::RefCell;
use std::rc::Rc;

use adw::gtk::glib;

type Change = Box<dyn FnOnce()>;

#[derive(Clone, Default)]
pub struct Later {
    /// The field and what to do about it.
    waiting: Rc<RefCell<Option<(usize, Change)>>>,
}

impl Later {
    /// Replaces the waiting change of the same field; one of another field is made first.
    /// With `hold` the change waits for [`Later::flush`], otherwise only for a moment.
    pub fn set(&self, field: usize, hold: bool, change: impl FnOnce() + 'static) {
        if self.waiting.borrow().as_ref().is_some_and(|w| w.0 != field) {
            self.flush();
        }
        self.waiting.replace(Some((field, Box::new(change))));
        if !hold {
            let this = self.clone();
            glib::idle_add_local_once(move || this.flush());
        }
    }

    /// Makes the waiting change now.
    pub fn flush(&self) {
        let waiting = self.waiting.take();
        if let Some((_, change)) = waiting {
            change();
        }
    }

    /// Forgets the waiting change: its field is gone.
    pub fn forget(&self) {
        self.waiting.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_change_of_a_field_is_made() {
        let done = Rc::new(RefCell::new(Vec::new()));
        let note = |text: &'static str| {
            let done = done.clone();
            move || done.borrow_mut().push(text)
        };
        let later = Later::default();
        later.set(1, true, note("empty"));
        later.set(1, true, note("full"));
        later.set(2, true, note("other"));
        assert_eq!(*done.borrow(), ["full"]);
        later.flush();
        later.flush();
        later.set(1, true, note("gone"));
        later.forget();
        later.flush();
        assert_eq!(*done.borrow(), ["full", "other"]);
    }
}
