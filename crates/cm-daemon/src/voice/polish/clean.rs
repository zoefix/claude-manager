//! What a model wrapped around its answer, taken away: `<think>` blocks, a stock lead-in
//! line ("Here is the polished text:", 「以下是整理後的提示詞：」), one code fence or result tag
//! around the whole answer.

const THINK_OPEN: &str = "<think>";
const THINK_CLOSE: &str = "</think>";
const FENCE: &str = "```";
/// A first line longer than this is content, whatever it starts with.
const MAX_LEAD_IN_CHARS: usize = 80;
/// How a lead-in line starts.
const LEAD_INS: [&str; 22] = [
    "here is",
    "here's",
    "here are",
    "sure",
    "okay",
    "ok,",
    "certainly",
    "below is",
    "the polished",
    "the rewritten",
    "the cleaned",
    "以下是",
    "以下为",
    "以下為",
    "下面是",
    "好的",
    "整理後",
    "整理后",
    "潤色後",
    "润色后",
    "以下は",
    "はい",
];
/// A first line that is only an acknowledgement.
const ACKNOWLEDGEMENTS: [&str; 8] = [
    "sure.",
    "sure!",
    "okay.",
    "ok.",
    "好的。",
    "好的！",
    "好。",
    "はい。",
];

pub(crate) fn clean(text: &str) -> String {
    let text = without_thinking(text);
    let text = without_lead_in(text.trim());
    let text = unwrapped(text.trim());
    text.trim().to_owned()
}

/// `<think>…</think>` anywhere; an unclosed one takes the rest; a closing tag with no
/// opening (the service cut the opening off) takes what came before it.
fn without_thinking(text: &str) -> String {
    let mut text = text.to_owned();
    if let Some(close) = find(&text, THINK_CLOSE)
        && find(&text[..close], THINK_OPEN).is_none()
    {
        text.replace_range(..close + THINK_CLOSE.len(), "");
    }
    while let Some(open) = find(&text, THINK_OPEN) {
        match find(&text[open..], THINK_CLOSE) {
            Some(close) => text.replace_range(open..open + close + THINK_CLOSE.len(), ""),
            None => text.truncate(open),
        }
    }
    text
}

/// Where `tag` starts in `text`, ignoring ASCII case.
fn find(text: &str, tag: &str) -> Option<usize> {
    text.to_ascii_lowercase().find(tag)
}

fn without_lead_in(text: &str) -> &str {
    let Some((first, rest)) = text.split_once('\n') else {
        return text;
    };
    let line = first.trim().to_lowercase();
    let is_short = line.chars().count() <= MAX_LEAD_IN_CHARS;
    let is_lead_in = (line.ends_with(':') || line.ends_with('：'))
        && LEAD_INS.iter().any(|start| line.starts_with(start));
    if is_short
        && (is_lead_in || ACKNOWLEDGEMENTS.contains(&line.as_str()))
        && !rest.trim().is_empty()
    {
        rest
    } else {
        text
    }
}

/// The inside of one fence, or of one `<result>`/`<transcript>` tag, around everything.
fn unwrapped(text: &str) -> &str {
    if let Some(inner) = text
        .strip_prefix(FENCE)
        .and_then(|rest| rest.strip_suffix(FENCE))
        && let Some((_language, body)) = inner.split_once('\n')
        && !body.contains(FENCE)
    {
        return body;
    }
    for tag in ["result", "transcript", "output"] {
        if let Some(inner) = text
            .strip_prefix(&format!("<{tag}>"))
            .and_then(|rest| rest.strip_suffix(&format!("</{tag}>")))
        {
            return inner;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_away_thinking() {
        assert_eq!(
            clean("<think>let me see</think>\n把它改成非同步。"),
            "把它改成非同步。"
        );
        assert_eq!(clean("前面<THINK>x</Think>後面"), "前面後面");
        assert_eq!(clean("答案<think>never closed"), "答案");
        assert_eq!(
            clean("reasoning without its opening</think>\nResult"),
            "Result"
        );
        assert_eq!(clean("<think>only thinking</think>"), "");
    }

    #[test]
    fn takes_away_a_stock_lead_in() {
        assert_eq!(
            clean("Here is the polished prompt:\nFix the login bug."),
            "Fix the login bug."
        );
        assert_eq!(
            clean("以下是整理後的提示詞：\n修好登入錯誤。"),
            "修好登入錯誤。"
        );
        assert_eq!(clean("好的。\n修好登入錯誤。"), "修好登入錯誤。");
        assert_eq!(clean("Sure, here it is:\nthen deploy"), "then deploy");
        assert_eq!(
            clean("Sure: run the tests\nthen deploy"),
            "Sure: run the tests\nthen deploy",
            "a lead-in line ends with its colon"
        );
        assert_eq!(
            clean("Requirements:\n- one\n- two"),
            "Requirements:\n- one\n- two",
            "content that ends with a colon stays"
        );
        assert_eq!(clean("Here is what I need:"), "Here is what I need:");
    }

    #[test]
    fn unwraps_one_fence_or_tag_around_everything() {
        assert_eq!(
            clean("```markdown\n# Goal\nFix it.\n```"),
            "# Goal\nFix it."
        );
        assert_eq!(clean("```\nplain\n```"), "plain");
        assert_eq!(
            clean("```rust\nfn a() {}\n```\nand\n```rust\nfn b() {}\n```"),
            "```rust\nfn a() {}\n```\nand\n```rust\nfn b() {}\n```"
        );
        assert_eq!(
            clean("Here's the result:\n```\nRun `cargo test`.\n```"),
            "Run `cargo test`."
        );
        assert_eq!(clean("<result>\n修好了\n</result>"), "修好了");
    }
}
