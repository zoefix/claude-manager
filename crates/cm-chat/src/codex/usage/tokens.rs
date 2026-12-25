//! Tokens as `thread/tokenUsage/updated` counts them: how full the context is, and what one
//! turn took.

use cm_chat_proto::TurnTokens;
use serde_json::Value;

/// What every conversation begins with. The official terminal leaves it out of both the context
/// and what is used of it.
const BASELINE: f64 = 12_000.0;

const NOTHING: TurnTokens = TurnTokens {
    input: 0,
    output: 0,
    cache_read: 0,
    cache_write: 0,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Tokens {
    context: Option<u64>,
    window: Option<u64>,
    /// The count of the whole conversation and that of the model's last answer, as last told.
    told: Option<(Count, Count)>,
    /// Of the turn that runs, or ran last.
    turn: Option<TurnTokens>,
}

/// One count of the server's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Count {
    /// With some counts the server tells no parts.
    all: u64,
    parts: TurnTokens,
}

impl Tokens {
    /// `usage`: `{total, last, modelContextWindow}`.
    pub(super) fn hear(&mut self, usage: &Value) {
        let Some((total, last)) = usage.get("total").zip(usage.get("last")) else {
            return;
        };
        self.window = usage.get("modelContextWindow").and_then(Value::as_u64);
        let (total, last) = (Count::of(total), Count::of(last));
        if self.told == Some((total, last)) {
            return;
        }
        self.context = Some(if self.is_filled(total) {
            total.all
        } else {
            last.all
        });
        let grown = self.grown(total, last);
        self.turn = Some(plus(self.turn.unwrap_or(NOTHING), grown));
        self.told = Some((total, last));
    }

    /// The model took no more, so the server sets the whole count to the size of the context
    /// and tells no parts of it. Compacting leaves that count as it is.
    fn is_filled(&self, total: Count) -> bool {
        let is_new = self.told.is_none_or(|(before, _)| before != total);
        is_new && total.all > 0 && total.parts == NOTHING
    }

    /// What was taken since the count before, those between that were not heard included. The
    /// first one told is of the whole conversation, and one that shrank began anew: only the
    /// last answer is sure to be new.
    fn grown(&self, total: Count, last: Count) -> TurnTokens {
        self.told
            .and_then(|(before, _)| minus(total.parts, before.parts))
            .unwrap_or(last.parts)
    }

    pub(super) fn begin_turn(&mut self) {
        self.turn = None;
    }

    pub(super) fn of_turn(&self) -> Option<TurnTokens> {
        self.turn.filter(|turn| *turn != NOTHING)
    }

    /// Tokens in the context after the model's last answer.
    pub(super) fn context(&self) -> Option<u64> {
        self.context
    }

    pub(super) fn window(&self) -> Option<u64> {
        self.window
    }

    /// How much of the context is used, as the official terminal reckons.
    pub(super) fn percent(&self) -> Option<f64> {
        let (used, window) = self.context.zip(self.window)?;
        let room = window as f64 - BASELINE;
        (room > 0.0).then(|| ((used as f64 - BASELINE) / room * 100.0).clamp(0.0, 100.0))
    }
}

impl Count {
    fn of(count: &Value) -> Self {
        let part = |key: &str| count.get(key).and_then(Value::as_u64).unwrap_or(0);
        let cache_read = part("cachedInputTokens");
        let cache_write = part("cacheWriteInputTokens");
        Self {
            all: part("totalTokens"),
            parts: TurnTokens {
                // `inputTokens` holds both of the cache's again.
                input: part("inputTokens").saturating_sub(cache_read.saturating_add(cache_write)),
                output: part("outputTokens"),
                cache_read,
                cache_write,
            },
        }
    }
}

fn plus(one: TurnTokens, other: TurnTokens) -> TurnTokens {
    TurnTokens {
        input: one.input.saturating_add(other.input),
        output: one.output.saturating_add(other.output),
        cache_read: one.cache_read.saturating_add(other.cache_read),
        cache_write: one.cache_write.saturating_add(other.cache_write),
    }
}

/// None where any part is less than `before`.
fn minus(now: TurnTokens, before: TurnTokens) -> Option<TurnTokens> {
    Some(TurnTokens {
        input: now.input.checked_sub(before.input)?,
        output: now.output.checked_sub(before.output)?,
        cache_read: now.cache_read.checked_sub(before.cache_read)?,
        cache_write: now.cache_write.checked_sub(before.cache_write)?,
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const WINDOW: u64 = 258_400;

    /// A count of `input`, of which `cached` came from the cache, and `output`.
    fn count(input: u64, cached: u64, output: u64) -> Value {
        json!({
            "totalTokens": input + output,
            "inputTokens": input,
            "cachedInputTokens": cached,
            "cacheWriteInputTokens": 0,
            "outputTokens": output,
            "reasoningOutputTokens": 0,
        })
    }

    /// A count the server tells no parts of.
    fn bare(all: u64) -> Value {
        json!({
            "totalTokens": all,
            "inputTokens": 0,
            "cachedInputTokens": 0,
            "cacheWriteInputTokens": 0,
            "outputTokens": 0,
            "reasoningOutputTokens": 0,
        })
    }

    fn usage(total: &Value, last: &Value) -> Value {
        json!({ "total": total, "last": last, "modelContextWindow": WINDOW })
    }

    fn took(input: u64, output: u64, cache_read: u64) -> Option<TurnTokens> {
        Some(TurnTokens {
            input,
            output,
            cache_read,
            cache_write: 0,
        })
    }

    #[test]
    fn counts_what_each_turn_took() {
        let mut tokens = Tokens::default();
        tokens.begin_turn();
        assert_eq!(tokens.of_turn(), None);
        tokens.hear(&usage(&count(11, 0, 7), &count(11, 0, 7)));
        assert_eq!(tokens.of_turn(), took(11, 7, 0));
        tokens.hear(&usage(&count(1_211, 800, 47), &count(1_200, 800, 40)));
        assert_eq!(tokens.of_turn(), took(411, 47, 800));
        assert_eq!(tokens.context(), Some(1_240));

        tokens.begin_turn();
        assert_eq!(tokens.of_turn(), None);
        // The server repeats what it told last as a turn begins.
        tokens.hear(&usage(&count(1_211, 800, 47), &count(1_200, 800, 40)));
        assert_eq!(tokens.of_turn(), None);
        tokens.hear(&usage(&count(1_222, 800, 54), &count(11, 0, 7)));
        tokens.hear(&usage(&count(1_222, 800, 54), &count(11, 0, 7)));
        assert_eq!(tokens.of_turn(), took(11, 7, 0));
        assert_eq!(tokens.context(), Some(18));
    }

    #[test]
    fn counts_only_the_last_answer_of_a_conversation_heard_from_the_middle() {
        let mut tokens = Tokens::default();
        tokens.hear(&usage(&count(71_277, 800, 189), &count(70_000, 0, 100)));
        assert_eq!(tokens.of_turn(), took(70_000, 100, 0));
        // Nobody listened to the one before.
        tokens.hear(&usage(&count(71_477, 900, 209), &count(100, 50, 10)));
        assert_eq!(tokens.of_turn(), took(70_100, 120, 100));
    }

    #[test]
    fn leaves_the_cache_out_of_the_input() {
        let mut tokens = Tokens::default();
        let mut answer = count(200_000, 150_000, 100);
        answer["cacheWriteInputTokens"] = json!(20_000);
        tokens.hear(&usage(&answer, &answer));
        assert_eq!(
            tokens.of_turn(),
            Some(TurnTokens {
                input: 30_000,
                output: 100,
                cache_read: 150_000,
                cache_write: 20_000,
            })
        );
        assert_eq!(tokens.context(), Some(200_100));
    }

    #[test]
    fn a_context_that_was_compacted_is_as_the_server_reckons_it() {
        let mut tokens = Tokens::default();
        tokens.hear(&usage(&count(1_312, 800, 54), &count(90, 0, 0)));
        tokens.begin_turn();
        tokens.hear(&usage(&count(1_312, 800, 54), &bare(6_466)));
        assert_eq!(tokens.context(), Some(6_466));
        assert_eq!(tokens.of_turn(), None);
    }

    #[test]
    fn a_context_the_model_refused_is_full() {
        let mut fresh = Tokens::default();
        fresh.hear(&usage(&bare(WINDOW), &bare(WINDOW)));
        assert_eq!(fresh.percent(), Some(100.0));

        // The answer before it is taken off the last count, down to nothing.
        let mut tokens = Tokens::default();
        tokens.hear(&usage(&count(261_000, 0, 400), &count(130_000, 0, 200)));
        for _ in 0..2 {
            tokens.hear(&usage(&bare(WINDOW), &bare(0)));
            assert_eq!(tokens.context(), Some(WINDOW));
            assert_eq!(tokens.of_turn(), took(130_000, 200, 0));
        }
        tokens.begin_turn();
        tokens.hear(&usage(&bare(WINDOW), &bare(6_466)));
        assert_eq!(tokens.context(), Some(6_466), "compacted since");
        let mut total = count(3_000, 0, 50);
        total["totalTokens"] = json!(WINDOW + 3_050);
        tokens.hear(&usage(&total, &count(3_000, 0, 50)));
        assert_eq!(tokens.context(), Some(3_050));
        assert_eq!(tokens.of_turn(), took(3_000, 50, 0));
    }

    #[test]
    fn reckons_the_context_as_the_official_terminal_does() {
        let percent = |used: u64, window: u64| {
            Tokens {
                context: Some(used),
                window: Some(window),
                ..Tokens::default()
            }
            .percent()
        };
        assert_eq!(percent(18, WINDOW), Some(0.0));
        assert_eq!(percent(12_000, WINDOW), Some(0.0));
        assert_eq!(percent(135_200, WINDOW), Some(50.0));
        assert_eq!(percent(WINDOW, WINDOW), Some(100.0));
        assert_eq!(percent(u64::MAX, WINDOW), Some(100.0));
        assert_eq!(percent(5_000, 12_000), None);
        assert_eq!(percent(5_000, 0), None);
    }

    #[test]
    fn makes_the_best_of_odd_counts() {
        let mut tokens = Tokens::default();
        for odd in [
            Value::Null,
            json!({ "total": count(11, 0, 7) }),
            json!([count(11, 0, 7)]),
        ] {
            tokens.hear(&odd);
            assert_eq!(tokens, Tokens::default());
        }
        let odd = json!({
            "totalTokens": -4,
            "inputTokens": 5,
            "cachedInputTokens": u64::MAX,
            "cacheWriteInputTokens": u64::MAX,
            "outputTokens": "7",
        });
        tokens.hear(&json!({ "total": odd, "last": odd }));
        tokens.hear(&json!({ "total": count(1, 0, 0), "last": odd }));
        assert_eq!(tokens.context(), Some(0));
        assert_eq!((tokens.window(), tokens.percent()), (None, None));
    }
}
