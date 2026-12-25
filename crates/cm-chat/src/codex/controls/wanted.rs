//! A switch of the model, the effort or both that the conversation this one was opened from asks
//! for. Like every choice here it goes along with the next message: so it waits only where a turn
//! runs, for the end of that, and what is chosen here meanwhile makes it void.

use crate::conversation::{SwitchPart, SwitchReport, SwitchStanding, WantedSwitch};

#[derive(Debug, Clone, Default)]
pub(super) struct Wanted {
    report: SwitchReport,
    /// The model is one the asker's own list has: where the list here does not, it is turned
    /// down. Any other, which the asker itself runs on, is the server's to judge.
    is_from_menu: bool,
    /// It came to nothing after whoever asked was told that it waits.
    has_failed_late: bool,
}

fn asked(value: String) -> SwitchPart {
    SwitchPart {
        value,
        standing: SwitchStanding::Waiting,
    }
}

/// The value of a part that has yet to go.
fn waiting(part: &Option<SwitchPart>) -> Option<&str> {
    part.as_ref()
        .filter(|part| part.standing == SwitchStanding::Waiting)
        .map(|part| part.value.as_str())
}

/// It came into force, or what it asked for `is_so` by now.
fn is_met(part: &SwitchPart, is_so: impl Fn(&str) -> bool) -> bool {
    part.standing.is_in_force() || (!part.standing.is_open() && is_so(&part.value))
}

impl Wanted {
    /// The newer word on each part counts; a part it does not name still goes, an effort after
    /// the newer model.
    pub(super) fn ask(&mut self, wanted: WantedSwitch) {
        let before = std::mem::take(&mut self.report);
        let before = if before.is_open() {
            before
        } else {
            SwitchReport::default()
        };
        self.has_failed_late = false;
        self.report = match (wanted.model, wanted.effort) {
            (Some(model), effort) => {
                self.is_from_menu = wanted.is_from_menu;
                SwitchReport {
                    model: Some(asked(model)),
                    effort: effort
                        .or_else(|| before.effort.map(|part| part.value))
                        .map(asked),
                }
            }
            (None, effort) => SwitchReport {
                model: before.model,
                effort: effort.map(asked).or(before.effort),
            },
        };
    }

    pub(super) fn model(&self) -> Option<&str> {
        waiting(&self.report.model)
    }

    /// The model that waits, where only a list that has it will do.
    pub(super) fn listed_model(&self) -> Option<&str> {
        self.model().filter(|_| self.is_from_menu)
    }

    pub(super) fn effort(&self) -> Option<&str> {
        waiting(&self.report.effort)
    }

    pub(super) fn settle_model(&mut self, standing: SwitchStanding) {
        // The effort was chosen for that model.
        if standing.is_failure()
            && let Some(effort) = &mut self.report.effort
            && effort.standing.is_open()
        {
            effort.standing = SwitchStanding::LeftOut;
        }
        if let Some(model) = &mut self.report.model {
            model.standing = standing;
        }
    }

    pub(super) fn settle_effort(&mut self, standing: SwitchStanding) {
        if let Some(effort) = &mut self.report.effort {
            effort.standing = standing;
        }
    }

    /// All that waits comes to `standing`.
    pub(super) fn settle_waiting(&mut self, standing: &SwitchStanding) {
        for part in [&mut self.report.model, &mut self.report.effort]
            .into_iter()
            .flatten()
        {
            if part.standing == SwitchStanding::Waiting {
                part.standing = standing.clone();
            }
        }
    }

    /// What became of the last switch asked for; none when none was.
    pub(super) fn report(&self) -> Option<&SwitchReport> {
        let report = &self.report;
        (report.model.is_some() || report.effort.is_some()).then_some(report)
    }

    /// The report while something of it waits, or where it came to nothing and what it asked for
    /// is not so by now either.
    pub(super) fn unmet(
        &self,
        is_model: impl Fn(&str) -> bool,
        is_effort: impl Fn(&str) -> bool,
    ) -> Option<&SwitchReport> {
        let (model, effort) = (self.report.model.as_ref(), self.report.effort.as_ref());
        let is_all_met = model.is_none_or(|part| is_met(part, is_model))
            && effort.is_none_or(|part| is_met(part, is_effort));
        (!is_all_met).then_some(&self.report)
    }

    pub(super) fn note_late_failure(&mut self) {
        self.has_failed_late = true;
    }

    /// The report of a switch that failed after whoever asked was told that it waits; once.
    pub(super) fn take_late_failure(&mut self) -> Option<SwitchReport> {
        std::mem::take(&mut self.has_failed_late).then(|| self.report.clone())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn asking(model: Option<&str>, effort: Option<&str>) -> WantedSwitch {
        WantedSwitch {
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            is_from_menu: model.is_some(),
        }
    }

    #[test]
    fn a_newer_word_takes_the_place_of_the_same_part_alone() {
        let mut wanted = Wanted::default();
        wanted.ask(asking(Some("gpt-6-luna"), Some("low")));
        wanted.ask(asking(None, Some("xhigh")));
        assert_eq!(wanted.model(), Some("gpt-6-luna"));
        assert_eq!(wanted.effort(), Some("xhigh"));
        assert_eq!(
            wanted.listed_model(),
            Some("gpt-6-luna"),
            "as it was asked for"
        );
        // An effort goes after the model, also after one that came later.
        wanted.settle_effort(SwitchStanding::NotOffered);
        wanted.ask(asking(Some("gpt-6.2-sol"), None));
        assert_eq!(wanted.model(), Some("gpt-6.2-sol"));
        assert_eq!(wanted.effort(), Some("xhigh"));
        // One that is over leaves nothing of itself.
        wanted.settle_waiting(&SwitchStanding::Done);
        wanted.ask(asking(Some("gpt-5.5"), None));
        assert_eq!(wanted.model(), Some("gpt-5.5"));
        assert_eq!(wanted.effort(), None);
    }

    #[test]
    fn a_model_that_fails_takes_its_effort_along() {
        let mut wanted = Wanted::default();
        wanted.ask(asking(Some("gpt-6-luna"), Some("low")));
        wanted.settle_model(SwitchStanding::NotOffered);
        let effort = wanted.report().and_then(|report| report.effort.as_ref());
        assert_eq!(
            effort.map(|part| &part.standing),
            Some(&SwitchStanding::LeftOut)
        );
    }

    #[test]
    fn has_nothing_to_tell_of_a_switch_nobody_asked_for() {
        let mut wanted = Wanted::default();
        assert_eq!(wanted.report(), None);
        assert_eq!(wanted.unmet(|_| false, |_| false), None);
        assert_eq!(wanted.take_late_failure(), None);
        wanted.settle_waiting(&SwitchStanding::Done);
        assert_eq!(wanted.report(), None);
    }
}
