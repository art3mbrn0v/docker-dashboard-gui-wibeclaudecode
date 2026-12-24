//! Numbers requests, so that a late answer to an old one can be dropped.

use std::cell::Cell;
use std::rc::Rc;

#[derive(Default)]
pub struct Turn(Rc<Cell<u64>>);

impl Turn {
    /// A new request begins; the tickets given out before are not current any more.
    pub fn next(&self) -> Ticket {
        self.0.set(self.0.get() + 1);
        self.current()
    }

    /// For a request that belongs to the last one.
    pub fn current(&self) -> Ticket {
        Ticket {
            turn: self.0.clone(),
            number: self.0.get(),
        }
    }
}

pub struct Ticket {
    turn: Rc<Cell<u64>>,
    number: u64,
}

impl Ticket {
    pub fn is_current(&self) -> bool {
        self.turn.get() == self.number
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_request_makes_the_old_one_late() {
        let turn = Turn::default();
        let first = turn.next();
        let same = turn.current();
        assert!(first.is_current() && same.is_current());
        let second = turn.next();
        assert!(!first.is_current() && !same.is_current() && second.is_current());
    }
}
