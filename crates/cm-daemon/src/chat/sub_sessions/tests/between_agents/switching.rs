//! Another effort for the sub-sessions a conversation has: it goes to those with its own agent
//! alone, as another has models and efforts of its own.

use pretty_assertions::assert_eq;

use super::*;
use crate::chat::sub_sessions::compare;

impl World {
    /// `parent` asks for high effort in `sessions`, or in all that are open.
    async fn switches(&self, parent: &Side, call: &str, sessions: Option<&[&str]>) -> Answered {
        let input = json!({"sessions": sessions, "effort": "high", "isAsked": true});
        let kind = AppRequestKind::SessionModel;
        let asked = self
            .rules()
            .call(&parent.live, call, kind, Some(input))
            .await;
        asked.expect("an answer")
    }

    /// How many the model menu of `parent` offers to switch along with it.
    async fn along_with(&self, parent: &Side) -> u32 {
        let models = compare(&self.service, &parent.live).await;
        models.expect("a count").open
    }
}

/// The id of each, and what is told of it.
fn rows_of(answered: &Answered) -> Vec<(&str, &str)> {
    let rows = answered.answers["sessions"].as_array().expect("rows");
    rows.iter()
        .map(|row| {
            let id = row["id"].as_str().expect("an id");
            (id, row["said"].as_str().expect("words"))
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_goes_to_those_with_its_own_agent_and_says_so_of_any_other() {
    let world = World::with(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let other = world.open(Codex, CHILD, Some(PARENT)).await;
    let ask = "High effort for all of them";
    parent.is_told_by_the_person(world.rules(), ask).await;
    let none = world.switches(&parent, "c-1", None).await;
    assert_eq!(none.decision, Decision::Deny);
    assert_eq!(
        none.message.as_deref(),
        Some(
            "Not switched: the open sub-sessions of this conversation are with another agent, \
             which has models of its own. The person can switch one in that conversation itself."
        )
    );
    assert_eq!(world.along_with(&parent).await, 0);

    let same = world.open(Claude, OTHER_CHILD, Some(PARENT)).await;
    let both = world
        .switches(&parent, "c-2", Some(&[CHILD, OTHER_CHILD]))
        .await;
    assert_eq!(both.decision, Decision::Allow, "{both:?}");
    let not_its_own = "not switched: it is with Codex, which has models of its own; the person \
                       can switch it there";
    assert_eq!(
        rows_of(&both),
        [(CHILD, not_its_own), (OTHER_CHILD, "effort high: waits")]
    );
    let is_asked = || same.script.sent("switch_effort").into_iter().next();
    assert_eq!(until("the switch", is_asked).await["level"], "high");

    let all = world.switches(&parent, "c-3", None).await;
    let reached: Vec<_> = rows_of(&all).into_iter().map(|(id, _)| id).collect();
    assert_eq!(reached, [OTHER_CHILD]);
    assert_eq!(world.along_with(&parent).await, 1);
    assert!(other.script.sent("switch_effort").is_empty());
}
