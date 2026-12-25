//! Its program ends by itself: what it had done until then counts, however short ago that was.

use cm_model::Provider;

use super::*;

/// Of the next line and the word of the end, both there, the run may look at either first: after
/// so many calls it has come upon the end before the last line.
const CALLS: usize = 20;

/// A member in the first turn of its task: an account's `provider`.
async fn at_work(provider: Provider) -> (Member, Running, ScriptedConversation) {
    let member = Member::new();
    let worker = TeamMemberRef::of(member.account, provider);
    let spec = member.lab.spec(worker, fresh("Do it"));
    let (run, conversation) = member.started_as(spec).await;
    takes(&conversation, "Do it").await;
    conversation.line(turn_start("t1"));
    (member, run, conversation)
}

/// The words of every turn that was said to be over.
fn turns_over(said: &[Output]) -> Vec<Option<&str>> {
    let turns = said.iter().filter_map(|output| match output {
        Output::TurnEnded { text } => Some(text.as_deref()),
        _ => None,
    });
    turns.collect()
}

#[tokio::test]
async fn a_turn_it_was_through_with_is_said_first() {
    for provider in Provider::ALL {
        for words in [Some("Done."), None] {
            for is_read in [false, true] {
                let (_member, run, conversation) = at_work(provider).await;
                conversation.lines(words.map(|words| says("t1", words)));
                conversation.line(turn_end("t1", "answer", ""));
                if is_read {
                    // The run waits a second yet for a turn that may follow by itself.
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                conversation.ended();
                let (end, said) = run.ended().await;
                assert!(
                    matches!(end, End::Exited { .. } | End::Transient { .. }),
                    "{end:?}"
                );
                assert_eq!(turns_over(&said), [words], "{is_read}, {end:?}");
            }
        }
    }
}

/// Cut off in the middle of its first, by its end or by hand, or of the one after it.
#[tokio::test]
async fn a_turn_it_was_not_through_with_is_not() {
    for provider in Provider::ALL {
        for lines in [
            vec![says("t1", "Half")],
            vec![says("t1", "Half"), turn_end("t1", "aborted", "")],
            vec![
                says("t1", "Done."),
                turn_end("t1", "answer", ""),
                turn_start("t2"),
            ],
        ] {
            let (_member, run, conversation) = at_work(provider).await;
            conversation.lines(lines);
            conversation.ended();
            let (end, said) = run.ended().await;
            assert!(turns_over(&said).is_empty(), "{end:?}: {said:?}");
        }
    }
}

#[tokio::test]
async fn a_limit_its_last_turn_ran_into_is_why_it_ended() {
    for provider in Provider::ALL {
        let (_member, run, conversation) = at_work(provider).await;
        for call in 0..CALLS {
            let id = format!("call{call}");
            let input = json!({ "command": "true" });
            conversation.lines([tool_start(&id, "Bash", &input), tool_end(&id)]);
        }
        conversation.line(turn_end("t1", "error", "You've hit your weekly limit"));
        conversation.ended();
        let (end, _) = run.ended().await;
        assert!(matches!(end, End::Limit { .. }), "{provider:?}: {end:?}");
    }
}
