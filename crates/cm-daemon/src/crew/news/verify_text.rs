//! Verification and a task that makes no progress, in 駕駛員's words (`docs/crew-board.md`
//! 〈驗證員〉,〈系統主動提醒〉5). Every sentence is in `newsLines.json`, which the app and the phone
//! read back by.

use super::{News, VerifyStep};

/// The most rounds a verification has.
const ROUNDS: u32 = cm_proto::MAX_CREW_REVIEW_ROUNDS;

fn quoted(title: &str) -> String {
    format!("“{}”", crate::team::stream::clean(title, 300))
}

fn name(name: &str) -> String {
    crate::team::stream::clean(name, 80)
}

/// The words of a `Verify` or `NoProgress`; any other news is none of these.
pub(super) fn entry(
    news: &News,
    data: &dyn Fn(&str) -> String,
    cut: &dyn Fn(&str) -> String,
) -> String {
    match news {
        News::Verify {
            task,
            title,
            member,
            verifier,
            step,
            round,
            ..
        } => {
            let (title, verifier) = (quoted(title), name(verifier));
            match step {
                VerifyStep::Started => format!(
                    "{verifier} is verifying {title} ({task}), round {round} of {ROUNDS}.\nNext: nothing; its verdict comes as news."
                ),
                VerifyStep::Waiting => format!(
                    "{title} ({task}) waits for its verifier {verifier}, which has no free seat; nobody else takes it.\nNext: nothing; it starts once {verifier} has a seat."
                ),
                VerifyStep::Passed => {
                    format!("{verifier} verified {title} ({task}): ready.\nNext: merge it.")
                }
                VerifyStep::SentBack => format!(
                    "{verifier} sent {title} ({task}) back to {} with its comments, round {round} of {ROUNDS}.\nNext: nothing; the fix goes back to {verifier}.",
                    name(member)
                ),
                VerifyStep::ToLead => format!(
                    "{verifier}'s verification of {title} ({task}) needs your judgment.\nNext: read it and its review, then merge it, send it more or close it."
                ),
            }
        }
        News::NoProgress {
            task,
            title,
            member,
            turns,
            last_tool,
        } => {
            let step = last_tool
                .as_deref()
                .map(|tool| format!("\nIts last step:\n{}", data(&cut(tool))))
                .unwrap_or_default();
            format!(
                "{} has gone {turns} turns on {} ({task}) without changing a file, committing or reporting.{step}\nNext: read it, send it what it needs, move it, or stop it.",
                name(member),
                quoted(title)
            )
        }
        _ => String::new(),
    }
}
