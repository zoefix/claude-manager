use cm_model::InstanceId;
use cm_proto::TeamMemberRef;

use super::pick::tests::card;
use super::testing::FakeCore;
use super::*;

fn leads() -> Arc<Leads> {
    Leads::new(Weak::new(), PathBuf::new(), Arc::new(FakeCore::default()))
}

fn slot(goal: &str, project: &str) -> (Arc<Slot>, mpsc::UnboundedReceiver<Command>) {
    let (commands, received) = mpsc::unbounded_channel();
    let goal = LeadGoal {
        id: goal.into(),
        project: project.into(),
        title: "Fix login".into(),
        folder: "/p".into(),
        session: None,
        lead: None,
        wanted: None,
        is_archived: false,
        lead_changes: Vec::new(),
    };
    (Slot::new(&goal, commands), received)
}

fn keep(leads: &Leads, slot: &Arc<Slot>) {
    leads.slots().insert(slot.goal.clone(), Arc::clone(slot));
}

#[test]
fn a_goal_opened_as_it_goes_idle_goes_on() {
    let leads = leads();
    let (slot, mut received) = slot("oabc12", "gabc12");
    keep(&leads, &slot);
    let (reply, _answer) = oneshot::channel();
    slot.send(Command::Open(Some(reply)));
    let mut settled = Vec::new();
    assert!(leads.release(&slot, &mut received, &mut settled, true));
    assert_eq!(settled.len(), 1, "it hears once a lead is chosen");
    assert!(leads.slot("oabc12").is_some(), "it keeps its place");
    assert!(
        !leads.release(&slot, &mut received, &mut settled, true),
        "nothing came since"
    );
    assert!(
        leads.slot("oabc12").is_none(),
        "the next opening makes a new one"
    );
}

#[test]
fn a_goal_that_ends_for_good_is_not_woken() {
    let leads = leads();
    let (slot, mut received) = slot("oabc12", "gabc12");
    keep(&leads, &slot);
    let (reply, _answer) = oneshot::channel();
    slot.send(Command::Open(Some(reply)));
    slot.send(Command::News);
    let mut settled = Vec::new();
    assert!(!leads.release(&slot, &mut received, &mut settled, false));
    assert_eq!(settled.len(), 1, "it still hears");
    assert!(leads.slot("oabc12").is_none());
}

#[test]
fn one_cards_last_seat_goes_to_one_goal() {
    let leads = leads();
    let account = InstanceId::generate();
    let lead = |id: &str, seats: u32| {
        let mut card = card(id, "Work", TeamMemberRef::Account(account));
        card.seats = seats;
        Lead::of(&card).unwrap()
    };
    let (first, _a) = slot("oabc12", "gabc12");
    let (second, _b) = slot("oxyz99", "gabc12");
    let (third, _c) = slot("omno34", "gabc12");
    let (elsewhere, _d) = slot("oqrs77", "gother");
    for slot in [&first, &second, &third, &elsewhere] {
        keep(&leads, slot);
    }
    assert!(leads.claim(&first, &lead("mwork1", 1)));
    assert_eq!(first.running().unwrap().account, account);
    assert_eq!(leads.led_by(&TeamMemberRef::Account(account)), ["oabc12"]);
    assert!(
        !leads.claim(&second, &lead("mwork1", 1)),
        "its one seat is taken"
    );
    assert!(leads.claim(&second, &lead("mwork1", 2)));
    assert!(
        leads.claim(&third, &lead("mwork2", 1)),
        "another card of the same account counts apart"
    );
    assert!(
        leads.claim(&elsewhere, &lead("mwork1", 1)),
        "another project's card counts apart"
    );
    assert!(
        leads.claim(&first, &lead("mwork1", 2)),
        "a goal taking it again does not count itself"
    );
}
