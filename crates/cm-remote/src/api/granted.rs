//! What `computer.get` gave a session beyond the first version: the chat contract's
//! capabilities a phone may declare ([`Capability::PHONE`]) and the [`PhoneFeature`]s, each
//! only when the phone asked for it and the computer serves it. The computer reads a session's
//! requests with them, and sends its new fields and values only where they were given.

use cm_chat_proto::{Capability, ChatHelloReply};

use super::computer::{Account, ComputerInfo, PhoneFeature};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Granted {
    chat: Vec<Capability>,
    features: Vec<PhoneFeature>,
}

impl Granted {
    /// Nothing beyond the first version: a session before `computer.get`, or an older phone.
    pub fn none() -> Self {
        Self::default()
    }

    /// Of what the phone asked for, what the computer serves; in the contract's own order.
    pub fn new(
        asked_chat: &[Capability],
        served_chat: &[Capability],
        asked_features: &[PhoneFeature],
        served_features: &[PhoneFeature],
    ) -> Self {
        Self {
            chat: Capability::PHONE
                .iter()
                .copied()
                .filter(|capability| {
                    asked_chat.contains(capability) && served_chat.contains(capability)
                })
                .collect(),
            features: PhoneFeature::granted(asked_features, served_features),
        }
    }

    pub fn has(&self, capability: Capability) -> bool {
        capability != Capability::Unknown && self.chat.contains(&capability)
    }

    pub fn has_feature(&self, feature: PhoneFeature) -> bool {
        feature != PhoneFeature::Unknown && self.features.contains(&feature)
    }

    /// The capabilities of [`Capability::PHONE`] given.
    pub fn chat(&self) -> &[Capability] {
        &self.chat
    }

    pub fn features(&self) -> &[PhoneFeature] {
        &self.features
    }

    /// What the chat contract's own checks read a request of this session with: what version 1
    /// gives every viewer, and what was given beyond it.
    pub fn chat_rights(&self) -> Vec<Capability> {
        let mut rights = Capability::V1.to_vec();
        rights.extend(self.chat.iter().copied());
        if self.has_feature(PhoneFeature::Codex) {
            rights.push(Capability::Codex);
        }
        rights
    }

    /// `info` as this session is told it: of the chat capabilities beyond version 1 and of the
    /// features, only those given; never one no phone may have. Without `codex`, nothing of it.
    pub(crate) fn tell(&self, info: &mut ComputerInfo) {
        let ChatHelloReply { capabilities, .. } = &mut info.chat;
        capabilities.retain(|capability| {
            Capability::V1.contains(capability) || self.chat.contains(capability)
        });
        info.features.clone_from(&self.features);
        if !self.has_feature(PhoneFeature::Codex) {
            let accounts = std::mem::take(&mut info.accounts);
            info.accounts = accounts
                .into_iter()
                .filter_map(Account::without_codex)
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::codex::CodexStanding;
    use super::*;

    #[test]
    fn gives_only_what_was_both_asked_for_and_served() {
        let granted = Granted::new(
            &[
                Capability::FullItems,
                Capability::Effort,
                Capability::Terminal,
                Capability::Unknown,
            ],
            &[
                Capability::FullItems,
                Capability::Retry,
                Capability::Terminal,
            ],
            &[PhoneFeature::Crew2, PhoneFeature::Unknown],
            &[],
        );
        assert_eq!(granted.chat(), [Capability::FullItems]);
        assert!(granted.has(Capability::FullItems));
        assert!(!granted.has(Capability::Effort));
        assert!(!granted.has(Capability::Terminal));
        assert!(!granted.has_feature(PhoneFeature::Crew2));
        assert!(granted.chat_rights().contains(&Capability::Images));
        assert!(!granted.chat_rights().contains(&Capability::Terminal));
        assert_eq!(Granted::none().chat_rights(), Capability::V1);
    }

    #[test]
    fn a_session_given_codex_talks_with_it() {
        let given = |asked: &[PhoneFeature], served: &[PhoneFeature]| {
            Granted::new(&[Capability::Codex], &[Capability::Codex], asked, served)
                .chat_rights()
                .contains(&Capability::Codex)
        };
        assert!(given(&[PhoneFeature::Codex], &[PhoneFeature::Codex]));
        assert!(!given(&[], &[PhoneFeature::Codex]), "not by its hello");
        assert!(
            !given(&[PhoneFeature::Codex], &[]),
            "not of an older computer"
        );
    }

    /// Without `codex`, an account that has both is told as it was before, and one that has
    /// nothing else not at all.
    #[test]
    fn an_accounts_codex_is_told_only_to_a_session_given_it() {
        let claude: Account = serde_json::from_value(json!({
            "id": "0192d3a4-7e5f-7c1b-9d2e-3f4a5b6c7d8e", "name": "Work", "colorIndex": 1,
        }))
        .unwrap();
        let both = Account {
            codex: Some(CodexStanding::Ready),
            ..claude.clone()
        };
        let alone = Account {
            has_claude: false,
            ..both.clone()
        };
        let accounts = vec![claude.clone(), both, alone];
        let told = |granted: &Granted| {
            let mut info: ComputerInfo = serde_json::from_value(json!({
                "name": "Studio", "platform": "mac", "appVersion": "0.1.72",
                "chat": { "protocol": 1, "minProtocol": 1, "capabilities": [] },
            }))
            .unwrap();
            info.accounts.clone_from(&accounts);
            granted.tell(&mut info);
            info.accounts
        };
        assert_eq!(told(&Granted::none()), [claude.clone(), claude.clone()]);
        let codex = [PhoneFeature::Codex];
        assert_eq!(told(&Granted::new(&[], &[], &codex, &codex)), accounts);
    }
}
