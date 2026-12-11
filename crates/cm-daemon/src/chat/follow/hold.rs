//! Whether a viewer's resize of the terminal waits while the runner reads the screen for
//! something under way (stage2.md, 畫面信任 2): a resize then would leave only the rows the CLI
//! drew since to read. The pace itself is the host's (`chat_host::tap::SizePace`).

use super::{Interest, ScreenFact};

/// A switch of the mode, the model or the effort is under way, or `interest` names an operation.
pub(crate) fn holds_resizes(is_switching: bool, interest: Interest) -> bool {
    is_switching || is_operation(interest)
}

/// Whether the screen is read for an operation under way: `/model` being read, images being
/// attached, fast mode being switched. The mode is always read, Ultracode whenever the session
/// is active, and a dialog may wait for the person for long, so none of them holds a resize.
fn is_operation(interest: Interest) -> bool {
    [
        ScreenFact::ModelDialog,
        ScreenFact::ImageMarkers,
        ScreenFact::Fast,
    ]
    .into_iter()
    .any(|fact| interest.contains(fact))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_switch_or_an_operation_under_way_holds_a_resize() {
        let read = |facts: &[ScreenFact]| facts.iter().copied().collect::<Interest>();
        assert!(!holds_resizes(false, read(&[ScreenFact::Mode])));
        assert!(!holds_resizes(
            false,
            read(&[ScreenFact::Mode, ScreenFact::Dialog, ScreenFact::Ultracode])
        ));
        for fact in [
            ScreenFact::ModelDialog,
            ScreenFact::ImageMarkers,
            ScreenFact::Fast,
        ] {
            assert!(
                holds_resizes(false, read(&[ScreenFact::Mode, fact])),
                "{fact:?}"
            );
        }
        assert!(holds_resizes(true, Interest::NONE));
    }
}
