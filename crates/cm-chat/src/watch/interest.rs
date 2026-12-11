//! Which of the screen's facts a conversation waits for: only their parsers run.

/// One fact the screen can tell, as the [`crate::conversation::Observation`] of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenFact {
    Mode,
    Dialog,
    ModelDialog,
    ImageMarkers,
    Fast,
    Ultracode,
    Menu,
}

impl ScreenFact {
    pub const ALL: [ScreenFact; 7] = [
        ScreenFact::Mode,
        ScreenFact::Dialog,
        ScreenFact::ModelDialog,
        ScreenFact::ImageMarkers,
        ScreenFact::Fast,
        ScreenFact::Ultracode,
        ScreenFact::Menu,
    ];

    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// A set of [`ScreenFact`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Interest(u8);

impl Interest {
    pub const NONE: Interest = Interest(0);

    pub fn with(self, fact: ScreenFact) -> Self {
        Self(self.0 | fact.bit())
    }

    pub fn contains(self, fact: ScreenFact) -> bool {
        self.0 & fact.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The facts in `self` and not in `other`.
    pub(crate) fn without(self, other: Interest) -> Self {
        Self(self.0 & !other.0)
    }
}

impl FromIterator<ScreenFact> for Interest {
    fn from_iter<I: IntoIterator<Item = ScreenFact>>(facts: I) -> Self {
        facts.into_iter().fold(Interest::NONE, Interest::with)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_each_fact_once_and_tells_what_another_set_lacks() {
        let both: Interest = [ScreenFact::Mode, ScreenFact::Fast, ScreenFact::Mode]
            .into_iter()
            .collect();
        assert!(both.contains(ScreenFact::Mode) && both.contains(ScreenFact::Fast));
        assert!(!both.contains(ScreenFact::Dialog));
        let mode = Interest::NONE.with(ScreenFact::Mode);
        assert_eq!(both.without(mode), Interest::NONE.with(ScreenFact::Fast));
        assert!(Interest::NONE.is_empty());
        let all: Interest = ScreenFact::ALL.into_iter().collect();
        assert!(ScreenFact::ALL.iter().all(|fact| all.contains(*fact)));
    }
}
