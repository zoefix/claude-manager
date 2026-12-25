//! `account.options`: the permission modes a new conversation of an account may start in, before
//! any of its conversations has been opened. Which of them a phone may choose, and which are
//! dangerous, `cm_remote`'s dispatcher marks for each phone.

use cm_chat_proto::PermissionModeId;
use cm_model::Provider;
use cm_remote::api::{AccountOptions, ModeChoice};

/// In the order to show them.
const CLAUDES_MODES: [PermissionModeId; 5] = [
    PermissionModeId::Default,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Plan,
    PermissionModeId::Auto,
    PermissionModeId::Bypass,
];

/// The permission modes every conversation with `provider` has, and nothing else yet.
pub(crate) fn modes_of(provider: Provider) -> AccountOptions {
    let modes = match provider {
        Provider::Claude => &CLAUDES_MODES[..],
        Provider::Codex => &cm_chat::codex::MODES[..],
    };
    AccountOptions {
        models: Vec::new(),
        model: None,
        modes: modes
            .iter()
            .map(|mode| ModeChoice::new(*mode, label(*mode)))
            .collect(),
        mode: None,
    }
}

fn label(mode: PermissionModeId) -> &'static str {
    match mode {
        PermissionModeId::Default => "Ask before edits",
        PermissionModeId::AcceptEdits => "Accept edits",
        PermissionModeId::Plan => "Plan",
        PermissionModeId::Auto => "Auto",
        PermissionModeId::Bypass => "Full access",
        // Nobody starts in either.
        PermissionModeId::DontAsk | PermissionModeId::Unknown => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cli_modes_say_which_let_claude_run_commands_without_asking() {
        let cli_modes = || modes_of(Provider::Claude);
        let marked: Vec<(PermissionModeId, bool)> = cli_modes()
            .modes
            .iter()
            .map(|mode| (mode.id, mode.is_dangerous))
            .collect();
        assert_eq!(
            marked,
            vec![
                (PermissionModeId::Default, false),
                (PermissionModeId::AcceptEdits, false),
                (PermissionModeId::Plan, false),
                (PermissionModeId::Auto, true),
                (PermissionModeId::Bypass, true),
            ]
        );
        assert!(cli_modes().modes.iter().all(|mode| !mode.is_allowed));
    }

    /// Codex has no `auto`: a phone that offered it would only be refused.
    #[test]
    fn codex_offers_the_modes_its_conversations_have() {
        let offered: Vec<(PermissionModeId, bool)> = modes_of(Provider::Codex)
            .modes
            .iter()
            .map(|mode| (mode.id, mode.is_dangerous))
            .collect();
        assert_eq!(
            offered,
            vec![
                (PermissionModeId::Default, false),
                (PermissionModeId::AcceptEdits, false),
                (PermissionModeId::Plan, false),
                (PermissionModeId::Bypass, true),
            ]
        );
    }
}
