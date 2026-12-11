//! What a phone is shown of words that hold a command a member asked to run: the computer alone
//! shows commands, and the scripts they run.

use cm_proto::CrewSpeaker;

use super::notice::{BY_RULE, deciders, heading_of};
use crate::crew::news::text::{SCRIPT_LABELS, SCRIPT_MORE};

/// What a phone is shown of `text` that holds a command a member asked to run, when it holds
/// one: the computer alone shows commands.
pub(crate) fn without_command(text: &str) -> Option<String> {
    let asked = without_asked(text);
    without_decided(asked.as_deref().unwrap_or(text)).or(asked)
}

/// The news 駕駛員 has of a command asked for, without the block that holds it.
fn without_asked(text: &str) -> Option<String> {
    // As `news::text` words a command's question.
    const BEFORE: &str = "). Read it whole:\n<data ";
    let mut shown = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(BEFORE) {
        shown.push_str(before);
        shown.push_str("). The command shows at the computer only.");
        // Only the block's own random mark ends it; a text cut short may have no end.
        rest = after
            .split_once(">\n")
            .and_then(|(mark, block)| block.split_once(&format!("\n</data {mark}>")))
            .map_or("", |(_, after)| after);
    }
    (!shown.is_empty()).then(|| without_script(shown + rest))
}

/// Without what the news says of a command's script: its path, and its lines or what changed in
/// it. Only a block's own random mark ends it; a text cut short is left out to its end.
fn without_script(mut text: String) -> String {
    let lines = |labels: &[&str]| -> Vec<String> {
        labels.iter().map(|label| format!("\n{label}\n")).collect()
    };
    let (labels, more) = (lines(&SCRIPT_LABELS), lines(&SCRIPT_MORE));
    let mut from = 0;
    while let Some((at, label)) = labels
        .iter()
        .filter_map(|label| Some((from + text.get(from..)?.find(label.as_str())?, label.len())))
        .min()
    {
        let mut end = block_end(&text, at + label);
        if let Some(after) = end
            && let Some(more) = more
                .iter()
                .find(|more| text[after..].starts_with(more.as_str()))
        {
            end = block_end(&text, after + more.len());
        }
        text.replace_range(at..end.unwrap_or(text.len()), "");
        from = at;
    }
    text
}

/// Where the data block that starts at `at` ends, past its closing line; `None` without one.
fn block_end(text: &str, at: usize) -> Option<usize> {
    let block = text.get(at..)?.strip_prefix("<data ")?;
    let (mark, inner) = block.split_once(">\n")?;
    let close = format!("\n</data {mark}>");
    let found = inner.find(&close)?;
    Some(text.len() - inner.len() + found + close.len())
}

/// A decision on one: who decided what, without the command or anything after it.
fn without_decided(text: &str) -> Option<String> {
    let (at, found) = [CrewSpeaker::Lead, CrewSpeaker::You]
        .into_iter()
        .flat_map(deciders)
        .chain([&BY_RULE])
        .flat_map(|who| [true, false].map(|is_approved| heading_of(who, is_approved)))
        .filter_map(|heading| Some((text.find(&heading)?, heading)))
        .min_by_key(|(at, _)| *at)?;
    Some(format!("{}{found}", &text[..at]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crew::asks::notice::{NOT_APPROVED, decision};

    #[test]
    fn a_decision_is_told_apart_from_its_command() {
        for (by, who) in [
            (CrewSpeaker::Lead, "The pilot (駕駛員)"),
            (CrewSpeaker::You, "The person"),
        ] {
            for (is_approved, did) in [(true, "approved"), (false, "refused")] {
                let text = decision("git push", by, is_approved, Some("then say so"));
                let cut = without_command(&format!("From the pilot: {text}")).unwrap();
                assert!(cut.starts_with("From the pilot: [Claude Manager "), "{cut}");
                let end = format!("] {who} {did} the command you asked about.");
                assert!(cut.ends_with(&end), "{cut}");
            }
        }
        let earlier = "[Claude Manager approval] The lead (監工) approved the command you asked \
                       about. Run it once, exactly as you asked it:\ngit push --force";
        assert_eq!(
            without_command(earlier).as_deref(),
            Some("[Claude Manager approval] The lead (監工) approved the command you asked about."),
            "a decision from before the role was renamed keeps its command at the computer"
        );
        assert_eq!(without_command("May I git push?"), None);
        assert_eq!(without_command(NOT_APPROVED), None);
    }
}
