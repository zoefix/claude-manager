//! What a notification says a reply came to: the last of its lines that says anything, without
//! Markdown's marks, as the phones' apps word it.

use std::borrow::Cow;

use cm_proto::chat::limits::{MAX_LINE_CHARS, cut_chars};
use cm_proto::chat::{CardAsk, CardState, ChatItem, ItemBody};

/// The last line of the agent's newest words, at most [`MAX_LINE_CHARS`].
pub(super) fn last_line(items: &[ChatItem]) -> Option<String> {
    last_lines(items, 1)
}

/// The last `count` lines of the agent's newest words, each at most [`MAX_LINE_CHARS`].
pub(super) fn last_lines(items: &[ChatItem], count: usize) -> Option<String> {
    items.iter().rev().find_map(|item| {
        let words = words_of(item)?;
        let mut lines: Vec<String> = words
            .lines()
            .rev()
            .filter_map(plain)
            .take(count)
            .map(|line| cut_chars(&line, MAX_LINE_CHARS).to_owned())
            .collect();
        lines.reverse();
        (!lines.is_empty()).then(|| lines.join("\n"))
    })
}

/// What `item` says to the person: words of the agent's, or what it asked in passing and has no
/// answer to. A card the work waits for is told of as one.
fn words_of(item: &ChatItem) -> Option<Cow<'_, str>> {
    match &item.body {
        ItemBody::Assistant { text, .. } => Some(Cow::Borrowed(text)),
        ItemBody::Card(card) if card.state == CardState::Pending => match &card.ask {
            CardAsk::Question {
                questions,
                is_in_passing: true,
            } => {
                let asked: Vec<&str> = questions.iter().map(|one| one.text.as_str()).collect();
                Some(Cow::Owned(asked.join("\n")))
            }
            _ => None,
        },
        _ => None,
    }
}

/// `line` in plain words; none of one that only fences, rules off or frames.
fn plain(line: &str) -> Option<String> {
    let line = line.trim();
    if line.starts_with("```") || line.starts_with("~~~") || !says_anything(line) {
        return None;
    }
    let words = if line.len() > 2 && line.starts_with('|') {
        let cells = line.trim_matches('|').split('|').map(inline);
        let cells: Vec<String> = cells.filter(|cell| !cell.is_empty()).collect();
        cells.join(" · ")
    } else {
        inline(unmarked(line))
    };
    says_anything(&words).then_some(words)
}

/// Whether `line` is more than punctuation and lines drawn.
fn says_anything(line: &str) -> bool {
    line.chars().any(|character| {
        !character.is_ascii_punctuation()
            && !character.is_whitespace()
            && !matches!(character, '\u{2010}'..='\u{2015}' | '\u{2500}'..='\u{257F}' | '\u{2022}' | '\u{B7}')
    })
}

/// `line` without what makes it a heading, a quote or an item of a list.
fn unmarked(line: &str) -> &str {
    let mut rest = line;
    while let Some((mark, after)) = rest.split_once([' ', '\t']) {
        let is_heading =
            mark.len() <= 6 && !mark.is_empty() && mark.bytes().all(|byte| byte == b'#');
        let digits = mark.trim_end_matches(['.', ')']);
        let is_number = digits.len() + 1 == mark.len()
            && (1..=3).contains(&digits.len())
            && digits.bytes().all(|byte| byte.is_ascii_digit());
        if !is_heading && !is_number && !matches!(mark, "-" | "*" | "+" | ">") {
            break;
        }
        rest = after.trim_start();
    }
    let boxed = ["[ ] ", "[x] ", "[X] "];
    let found = boxed.iter().find_map(|mark| rest.strip_prefix(mark));
    found.map_or(rest, str::trim_start)
}

/// `words` without the marks inside a line: bold, code, struck out, and where a link goes.
fn inline(words: &str) -> String {
    let words = words.replace("**", "").replace("~~", "").replace('`', "");
    unlinked(words.trim()).into_owned()
}

/// Each `[words](place)` as its words alone.
fn unlinked(line: &str) -> Cow<'_, str> {
    let Some(middle) = line.find("](") else {
        return Cow::Borrowed(line);
    };
    let (before, after) = (&line[..middle], &line[middle + 2..]);
    let (Some(open), Some(close)) = (before.rfind('['), after.find(')')) else {
        return Cow::Borrowed(line);
    };
    let ahead = before[..open].strip_suffix('!').unwrap_or(&before[..open]);
    let rest = unlinked(&after[close + 1..]);
    Cow::Owned(format!("{ahead}{}{rest}", &before[open + 1..]))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn item(body: ItemBody) -> ChatItem {
        ChatItem {
            id: "a".into(),
            order: 1,
            at: "2026-11-21T08:00:00Z".parse().unwrap(),
            fallback: None,
            body,
        }
    }

    fn said(text: &str) -> ChatItem {
        item(ItemBody::Assistant {
            text: text.into(),
            text_total: None,
            is_streaming: false,
        })
    }

    /// Asks which colour, and what the page is called.
    fn asks(is_in_passing: bool, state: &str) -> ChatItem {
        let options = json!([{"label": "藍色"}, {"label": "綠色"}]);
        let questions = json!([
            {"text": "登入頁要用**哪一種**顏色？", "options": options},
            {"text": "這一頁叫什麼？", "options": []},
        ]);
        let body = json!({
            "kind": "card",
            "ask": {"kind": "question", "questions": questions, "isInPassing": is_in_passing},
            "state": {"state": state},
        });
        item(serde_json::from_value(body).unwrap())
    }

    fn line(text: &str) -> Option<String> {
        last_line(&[said(text)])
    }

    #[test]
    fn a_line_that_only_fences_or_frames_is_passed_over() {
        for text in [
            "跑 just check。\n```",
            "跑 just check。\n```\n```\n~~~",
            "跑 just check。\n\n---\n",
            "跑 just check。\n***\n___\n===",
            "跑 just check。\n| --- | :-: |",
            "跑 just check。\n|---|---|\n+----+\n└──────┘",
            "跑 just check。\n  —— \n·",
            "跑 just check。\n}\n```rust",
        ] {
            assert_eq!(line(text).as_deref(), Some("跑 just check。"), "{text}");
        }
        assert_eq!(line("```\n---\n"), None);
        assert_eq!(
            last_line(&[said("說完了"), said("---")]).as_deref(),
            Some("說完了")
        );
        assert_eq!(line("好了\n\u{1F44D}").as_deref(), Some("\u{1F44D}"));
    }

    #[test]
    fn what_it_asks_in_passing_is_the_last_it_said() {
        let asked = [said("頁面做好了"), asks(true, "pending")];
        assert_eq!(last_line(&asked).as_deref(), Some("這一頁叫什麼？"));
        assert_eq!(
            last_lines(&asked, 3).as_deref(),
            Some("登入頁要用哪一種顏色？\n這一頁叫什麼？")
        );
        for other in [asks(true, "cancelled"), asks(false, "pending")] {
            let items = [said("頁面做好了"), other];
            assert_eq!(last_line(&items).as_deref(), Some("頁面做好了"));
        }
    }

    #[test]
    fn markdowns_marks_go_and_its_words_stay() {
        for (text, plain) in [
            (
                "| 一週卡片的版面 | **設計** | 進行中 |",
                "一週卡片的版面 · 設計 · 進行中",
            ),
            ("- [ ] **派工** `app.txt`", "派工 app.txt"),
            ("- [x] 完成", "完成"),
            ("### 結論", "結論"),
            ("> - 1. 下一步", "下一步"),
            ("2) ~~舊的~~ 新的", "舊的 新的"),
            (
                "看 [說明](https://example.com/a) 與 ![圖](b.png)。",
                "看 說明 與 圖。",
            ),
            (" 2*3 還是 a|b？ ", "2*3 還是 a|b？"),
            ("在 __init__.py 與 a_b_c", "在 __init__.py 與 a_b_c"),
            ("array[0](x 沒有結尾", "array[0](x 沒有結尾"),
            ("-1 度", "-1 度"),
            ("#42 修好了", "#42 修好了"),
            ("2026. 12 月", "2026. 12 月"),
        ] {
            assert_eq!(line(text).as_deref(), Some(plain), "{text}");
        }
    }
}
