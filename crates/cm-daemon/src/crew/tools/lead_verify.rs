//! What `start` says of who verifies each task (`docs/crew-board.md`〈驗證員〉): the card it named,
//! the project's default, or nobody and why, from the facts the task keeps.

use cm_proto::{CrewVerification, CrewVerifyChoice, CrewVerifySkip, CrewVerifyState};

/// Who verifies a task just handed out, in a sentence; nothing for a project without verifiers,
/// where nobody ever does.
pub(super) fn verify_line(verification: &CrewVerification, has_verifiers: bool) -> Option<String> {
    let name = verification
        .member_name
        .as_deref()
        .unwrap_or("its verifier");
    let line = match (verification.state, verification.skip, verification.chosen) {
        (CrewVerifyState::Skipped, Some(CrewVerifySkip::Declined), _) => {
            "Nobody verifies it: you passed verify false.".to_owned()
        }
        (CrewVerifyState::Skipped, Some(CrewVerifySkip::Review), _) => {
            "Nobody verifies it: it is a review itself.".to_owned()
        }
        (CrewVerifyState::Skipped, Some(CrewVerifySkip::NoBranch), _) => {
            "Nobody verifies it: it works in the goal's worktree, so it has no branch to verify."
                .to_owned()
        }
        (CrewVerifyState::Skipped, _, _) if !has_verifiers => return None,
        (CrewVerifyState::Skipped, _, _) => {
            "Nobody verifies it: you named no verifier and the project has no default one; name \
             one with verify to have it verified."
                .to_owned()
        }
        (_, _, Some(CrewVerifyChoice::Default)) => format!(
            "{name}, the project's default verifier, verifies it once it reports done; it merges \
             after a ready verdict."
        ),
        _ => format!("{name} verifies it once it reports done; it merges after a ready verdict."),
    };
    Some(line)
}

/// A warning when its verifier works with the same family of models as its author, which tends
/// to miss what the author missed.
pub(super) fn same_family(verification: &CrewVerification) -> Option<String> {
    verification.is_same_family.then(|| {
        let name = verification
            .member_name
            .as_deref()
            .unwrap_or("its verifier");
        format!(
            "{name} works with the same family of models as its author and may miss what the \
             author missed: a verifier of another family checks more"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by(chosen: CrewVerifyChoice, is_same_family: bool) -> CrewVerification {
        CrewVerification {
            state: CrewVerifyState::Pending,
            member: Some("m1a2b3".to_owned()),
            member_name: Some("審查".to_owned()),
            chosen: Some(chosen),
            skip: None,
            review: None,
            round: 0,
            is_same_family,
        }
    }

    fn skipped(skip: CrewVerifySkip) -> CrewVerification {
        CrewVerification {
            state: CrewVerifyState::Skipped,
            member: None,
            member_name: None,
            chosen: None,
            skip: Some(skip),
            review: None,
            round: 0,
            is_same_family: false,
        }
    }

    #[test]
    fn start_says_who_verifies_and_why_nobody_does() {
        let named = verify_line(&by(CrewVerifyChoice::Named, false), true).unwrap();
        assert!(named.starts_with("審查 verifies it"), "{named}");
        let default = verify_line(&by(CrewVerifyChoice::Default, false), true).unwrap();
        assert!(
            default.contains("the project's default verifier"),
            "{default}"
        );
        for (skip, said) in [
            (CrewVerifySkip::Declined, "verify false"),
            (CrewVerifySkip::Review, "a review"),
            (CrewVerifySkip::NoBranch, "no branch"),
            (CrewVerifySkip::NoVerifier, "no default"),
        ] {
            let line = verify_line(&skipped(skip), true).unwrap();
            assert!(line.contains(said), "{line}");
        }
        assert_eq!(
            verify_line(&skipped(CrewVerifySkip::NoVerifier), false),
            None
        );
        assert_eq!(same_family(&by(CrewVerifyChoice::Named, false)), None);
        let warned = same_family(&by(CrewVerifyChoice::Named, true)).unwrap();
        assert!(
            warned.starts_with("審查 works with the same family"),
            "{warned}"
        );
    }
}
