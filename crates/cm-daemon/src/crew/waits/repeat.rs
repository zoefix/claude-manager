//! A watch of the lead's that goes on after it holds (`repeat`): told again at most every
//! `every_minutes`, of what changed since it last held.

use cm_proto::{ApiError, DEFAULT_CREW_WATCH_EVERY_MINUTES, MAX_CREW_WATCH_HOURS};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::check::ReadTo;
use super::condition::Wanted;
use crate::crew::directory::validate::invalid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Repeat {
    pub(super) every_minutes: u32,
    /// How many times it held.
    #[serde(default)]
    pub(super) times: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) last: Option<Timestamp>,
    /// Of a log: how far it was read when it last held, or when it was asked; what comes after
    /// is new to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) read_to: Option<ReadTo>,
}

impl Repeat {
    /// Whether it is looked at again by `now`: not before `every_minutes` passed since it held.
    pub(super) fn is_due(&self, now: Timestamp) -> bool {
        let every = SignedDuration::from_mins(i64::from(self.every_minutes));
        self.last
            .is_none_or(|last| last.checked_add(every).is_ok_and(|due| now >= due))
    }
}

/// What `repeat` and `every_minutes` ask: a file, files or a log may go on after it holds.
pub(super) fn asked(
    wanted: &Wanted,
    is_asked: bool,
    every: Option<u32>,
) -> Result<Option<Repeat>, ApiError> {
    if !is_asked {
        return match every {
            Some(_) => Err(invalid(
                "every_minutes",
                "alone",
                "every_minutes goes with repeat",
            )),
            None => Ok(None),
        };
    }
    if !matches!(
        wanted,
        Wanted::File(_) | Wanted::Files(_) | Wanted::Log { .. }
    ) {
        return Err(invalid(
            "repeat",
            "kind",
            "repeat goes with file, files or log: the others happen once",
        ));
    }
    let every = every.unwrap_or(DEFAULT_CREW_WATCH_EVERY_MINUTES);
    let most = MAX_CREW_WATCH_HOURS * 60;
    if !(1..=most).contains(&every) {
        return Err(invalid(
            "every_minutes",
            "range",
            format!("every_minutes is 1 to {most}"),
        ));
    }
    Ok(Some(Repeat {
        every_minutes: every,
        times: 0,
        last: None,
        read_to: None,
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// SRPTGR5E: it rests `every_minutes` after it held, and not before it first did.
    #[test]
    fn it_is_looked_at_again_once_its_minutes_passed() {
        let now = Timestamp::now();
        let mut repeat = asked(&Wanted::File("a".into()), true, None)
            .unwrap()
            .unwrap();
        assert_eq!(repeat.every_minutes, DEFAULT_CREW_WATCH_EVERY_MINUTES);
        assert!(repeat.is_due(now));
        repeat.last = Some(now);
        assert!(!repeat.is_due(now + SignedDuration::from_mins(4)));
        assert!(repeat.is_due(now + SignedDuration::from_mins(5)));
    }
}
