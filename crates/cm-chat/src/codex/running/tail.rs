//! The end of what a command writes: that is where it stands, and all that is kept of it.

/// What is kept while it runs.
pub(super) const MAX_TAIL_BYTES: usize = 32 * 1024;

/// The last `max` bytes of `text`, without a character cut in two.
pub(super) fn end_of(text: &str, max: usize) -> &str {
    let from = text.ceil_char_boundary(text.len().saturating_sub(max));
    text.get(from..).unwrap_or_default()
}

/// Adds `piece` and lets go of what is too far back.
pub(super) fn append(tail: &mut String, piece: &str) {
    tail.push_str(end_of(piece, MAX_TAIL_BYTES));
    let kept = end_of(tail, MAX_TAIL_BYTES).len();
    tail.drain(..tail.len() - kept);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_whole_characters_only() {
        assert_eq!(end_of("line 3\n", 100), "line 3\n");
        assert_eq!(end_of("line 3\n", 2), "3\n");
        assert_eq!(end_of("a\u{1f600}b", 5), "\u{1f600}b");
        for max in 1..5 {
            assert_eq!(end_of("a\u{1f600}b", max), "b", "{max}");
        }
        assert_eq!(end_of("a\u{1f600}", 3), "");
        assert_eq!(end_of("abc", 0), "");
        assert_eq!(end_of("", 5), "");
    }

    #[test]
    fn never_grows_past_its_room() {
        let mut tail = String::new();
        for index in 0..10_000 {
            append(&mut tail, &format!("{index} \u{4f60}\u{597d}\n"));
            assert!(tail.len() <= MAX_TAIL_BYTES);
        }
        assert!(tail.ends_with("\n9999 \u{4f60}\u{597d}\n"));
        assert!(tail.len() > MAX_TAIL_BYTES - 4, "no more goes than has to");
        append(&mut tail, "");
        assert!(tail.ends_with("\n9999 \u{4f60}\u{597d}\n"));
        append(&mut tail, &"x".repeat(MAX_TAIL_BYTES * 3));
        assert_eq!(tail, "x".repeat(MAX_TAIL_BYTES), "one long piece");
    }
}
