use cm_chat_proto::desktop::{ChatDesktop, DesktopCardInput, DesktopTaskKind, DesktopTaskState};
use cm_chat_proto::limits::encoded_len;
use cm_chat_proto::{ChatRef, ModelTier, Usd};
use cm_model::Provider;
use cm_remote::api::limits::{MAX_BODY_BYTES, MAX_PANEL_TASKS, PANEL_TASK_RESULT_BYTES};
use cm_remote::api::{
    ChatPanel, PanelMcpStatus, PanelPlanStatus, PanelTaskKind, PanelTaskState, PanelTier,
    SlashRoute,
};

use super::fit::fit;
use super::made;
use crate::remote::api::shown::Sight;
use crate::remote::testing::chats::chat;
use crate::remote::testing::desktop::{desktop, task};

fn panel_of(chat: ChatRef, desktop: Option<ChatDesktop>, sight: Sight) -> ChatPanel {
    made::panel_of(chat, Provider::Claude, desktop, sight)
}

fn words(panel: &cm_remote::api::ChatPanel, mark: &str) -> Vec<String> {
    let text = serde_json::to_string(panel).unwrap();
    let mut found: Vec<String> = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|word| word.ends_with(mark))
        .map(str::to_owned)
        .collect();
    found.sort();
    found.dedup();
    found
}

#[test]
fn a_panel_names_no_place_of_the_computers_whatever_the_phone_was_given() {
    for sight in [Sight::Lines, Sight::Full] {
        let panel = panel_of(chat(), Some(desktop()), sight);
        assert_eq!(words(&panel, "SECRET"), Vec::<String>::new(), "{sight:?}");
    }
}

#[test]
fn without_full_items_a_task_has_no_summary_or_result_and_no_card_its_input() {
    let panel = panel_of(chat(), Some(desktop()), Sight::Lines);
    assert_eq!(words(&panel, "FULL"), Vec::<String>::new());
    assert!(panel.cards.is_empty());
    assert!(
        panel
            .tasks
            .iter()
            .all(|task| task.summary.is_empty() && task.result.is_empty())
    );
    assert!(panel.tasks.iter().all(|task| task.result_total.is_none()));
    let full = panel_of(chat(), Some(desktop()), Sight::Full);
    assert_eq!(
        words(&full, "FULL"),
        ["NEW-FULL", "OLD-FULL", "RESULT-FULL", "SUMMARY-FULL"]
    );
    let first = &full.tasks[0];
    assert!(first.result.len() <= PANEL_TASK_RESULT_BYTES);
    assert_eq!(
        first.result_total,
        Some(40_000),
        "the rest by chat.taskOutput"
    );
}

#[test]
fn a_panel_says_what_the_computers_app_shows_in_the_phones_words() {
    let panel = panel_of(chat(), Some(desktop()), Sight::Lines);
    assert_eq!(panel.chat, chat());
    assert_eq!(panel.plan[0].status, PanelPlanStatus::InProgress);
    let usage = panel.usage.clone().unwrap();
    assert_eq!(usage.context_tokens, Some(41_234));
    assert_eq!(usage.context_percent, Some(21));
    assert_eq!(usage.rate_limits[0].percent_used, 100, "a share is 0–100");
    assert_eq!(usage.cost_usd, Some(Usd(1.25)));
    assert_eq!(panel.context.clone().unwrap().percent, 21);
    let servers = panel.mcp_servers.clone().unwrap();
    assert_eq!(servers[0].status, PanelMcpStatus::NeedsAuth);
    assert_eq!(panel.commands[0].route, SlashRoute::Conversation);
    assert_eq!(panel.suggestion.as_deref(), Some("Run the tests"));
    assert!(panel.announcements.clone().unwrap().is_from_organization);
    let kinds: Vec<(PanelTaskKind, PanelTaskState)> = panel
        .tasks
        .iter()
        .map(|task| (task.kind, task.state))
        .collect();
    assert_eq!(
        kinds,
        [
            (PanelTaskKind::Agent, PanelTaskState::Done),
            (PanelTaskKind::Shell, PanelTaskState::Running)
        ]
    );
    assert_eq!(panel.tasks[0].latest_tool.as_deref(), Some("Grep"));
    assert_eq!(panel.tasks[0].step_count, 7);
    assert_eq!(panel.outcomes[0].key, "k1");
    assert_eq!(panel.stream_chars, 120);
    assert!(!panel.is_cut);
    assert_eq!(
        panel_of(chat(), None, Sight::Full),
        cm_remote::api::ChatPanel::empty(chat())
    );
}

#[test]
fn each_command_says_where_it_lands_as_the_computers_app_sorts_it() {
    let mut shown = desktop();
    shown.commands = ["config", "context", "effort", "compact", "Login"]
        .into_iter()
        .map(|name| cm_chat_proto::desktop::DesktopSlashCommand {
            name: name.to_owned(),
            description: String::new(),
            is_skill: false,
        })
        .collect();
    let panel = panel_of(chat(), Some(shown), Sight::Lines);
    let routes: Vec<SlashRoute> = panel.commands.iter().map(|command| command.route).collect();
    assert_eq!(
        routes,
        [
            SlashRoute::Terminal,
            SlashRoute::Context,
            SlashRoute::Effort,
            SlashRoute::Conversation,
            SlashRoute::Terminal
        ]
    );
}

/// What a command is called says nothing of where it lands with Codex, which opens no screens;
/// and what the computer says on a card a phone reads in the card, with either.
#[test]
fn a_panel_of_codexs_sends_every_command_and_either_tells_a_card_once() {
    let mut shown = desktop();
    shown.commands = ["config", "review", "Login"]
        .into_iter()
        .map(|name| cm_chat_proto::desktop::DesktopSlashCommand {
            name: name.to_owned(),
            description: String::new(),
            is_skill: false,
        })
        .collect();
    shown.cards = ["request-1", "request-1/words"]
        .into_iter()
        .map(|card| DesktopCardInput {
            card: card.to_owned(),
            input: None,
            can_remember: false,
        })
        .collect();
    let of = |provider| {
        let panel = made::panel_of(chat(), provider, Some(shown.clone()), Sight::Full);
        let routes: Vec<SlashRoute> = panel.commands.iter().map(|command| command.route).collect();
        (routes, panel.cards.len())
    };
    let sent = vec![SlashRoute::Conversation; 3];
    assert_eq!(of(Provider::Codex), (sent, 1));
    let (routes, cards) = of(Provider::Claude);
    assert_eq!(routes[0], SlashRoute::Terminal);
    assert_eq!(cards, 1);
}

#[test]
fn a_panel_of_codexs_lists_the_speeds_and_says_which_the_next_message_goes_at() {
    let mut shown = desktop();
    assert_eq!(
        panel_of(chat(), Some(shown.clone()), Sight::Full)
            .modes
            .tiers,
        []
    );
    let fast = ModelTier {
        id: "priority".to_owned(),
        label: "Fast".to_owned(),
        description: Some("1.5x speed, increased usage".to_owned()),
    };
    shown.modes.tiers = vec![fast];
    shown.modes.tier = Some("priority".to_owned());
    shown.modes.is_switching_tier = true;
    let panel = made::panel_of(chat(), Provider::Codex, Some(shown), Sight::Lines);
    let listed = PanelTier {
        id: "priority".to_owned(),
        label: "Fast".to_owned(),
        description: Some("1.5x speed, increased usage".to_owned()),
    };
    assert_eq!(panel.modes.tiers, [listed]);
    assert_eq!(panel.modes.tier.as_deref(), Some("priority"));
    assert!(panel.modes.is_switching_tier);
}

/// What the daemon says on a card of its own is no tool's input, whoever the conversation is with.
#[test]
fn a_panel_tells_the_daemons_own_card_once() {
    let mut shown = desktop();
    shown.cards = vec![DesktopCardInput {
        card: "own-exchanges-1/words".to_owned(),
        input: Some(serde_json::json!([])),
        can_remember: false,
    }];
    for provider in Provider::ALL {
        let panel = made::panel_of(chat(), provider, Some(shown.clone()), Sight::Full);
        assert_eq!(panel.cards.len(), 0, "{provider:?}");
    }
}

#[test]
fn a_panel_too_large_for_an_answer_gives_up_finished_tasks_first() {
    let mut shown = desktop();
    shown.tasks = (0..80)
        .map(|at| {
            let state = if at % 2 == 0 {
                DesktopTaskState::Running
            } else {
                DesktopTaskState::Done
            };
            let mut long = task(&at.to_string(), DesktopTaskKind::Agent, state);
            long.title = "\u{1}".repeat(2_000);
            long
        })
        .collect();
    let panel = panel_of(chat(), Some(shown), Sight::Full);
    assert!(encoded_len(&panel).unwrap() < MAX_BODY_BYTES);
    assert!(panel.is_cut);
    assert!(panel.tasks.len() <= MAX_PANEL_TASKS);
    let running = panel
        .tasks
        .iter()
        .filter(|task| task.state == PanelTaskState::Running)
        .count();
    assert!(running > 0, "running tasks go last");
    assert!(
        panel.tasks.last().is_some_and(|task| task.id == "78"),
        "the newest"
    );

    let mut everything = panel.clone();
    everything.suggestion = Some("\u{1}".repeat(MAX_BODY_BYTES));
    fit(&mut everything);
    assert!(encoded_len(&everything).unwrap() < MAX_BODY_BYTES);
    assert!(everything.tasks.is_empty() && everything.suggestion.is_none());
}
