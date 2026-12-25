//! The Live Activity as the subsystem's task drives it: any change of
//! the conversations, 協作, the notifications or the phones makes it look at what works, at
//! most once a second; the pace decides whether anything goes; each iPhone's summary is built in
//! its language, sealed with its key and posted for all of them in one submission.

use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::ChatRef;
use cm_remote::DeviceId;
use cm_remote::api::PhoneCapability;
use cm_remote::live::{LiveKey, LivePhase, LiveSummary};
use tokio::time::Instant;

use super::push::subject_of;
use super::push_prefs::prefs_of;
use super::{Actor, Internal};
use crate::remote::api::Chats;
use crate::remote::list::words::Language;
use crate::remote::live::build::{PhoneView, summarize};
use crate::remote::live::inputs::{LiveInputs, Sources, complete, gather, prepare};
use crate::remote::live::pace::{Said, Step};
use crate::remote::live::send::{LiveAnswer, LiveRefusal, LiveSubmission, MAX_LIVE_PHONES};
use crate::remote::live::stretch::Stretch;
use crate::remote::live::{TAKEN_FOR, UNSUPPORTED_FOR};
use crate::remote::push::collapse;
use crate::remote::push::crew::Subject;
use crate::remote::secrets::PhoneId;

/// The platform of the phones that have a Live Activity.
const IOS: &str = "ios";

/// What summaries say, and the conversations among it that are read first.
type Prepared = (LiveInputs, Vec<Option<ChatRef>>);

/// One iPhone the summaries go to.
struct Target {
    phone: PhoneId,
    device: DeviceId,
    key: LiveKey,
    view: PhoneView,
}

impl Actor {
    /// Whether summaries may go at all: phone remote control on, signed in and paired.
    pub(super) fn may_send_live(&self) -> bool {
        self.is_enabled && self.member.is_signed_in() && self.pairings().is_some()
    }

    /// Something that may change a summary happened.
    pub(super) fn poke_live(&mut self) {
        self.live.poke(Instant::now());
    }

    /// A phone's preferences or key changed: its summary goes at once.
    pub(super) fn force_live(&mut self) {
        self.live.force(Instant::now());
    }

    pub(super) fn live_deadline(&self) -> Option<Instant> {
        self.may_send_live()
            .then(|| self.live.next_deadline())
            .flatten()
    }

    pub(super) fn tick_live(&mut self, now: Instant) {
        if self.may_send_live() && self.live.is_due(now) {
            self.look_live(now);
        }
    }

    /// The phone is no longer paired: the server drops this computer's summary for it at once.
    pub(super) fn live_removed(&mut self, phone: PhoneId, device: DeviceId, platform: &str) {
        self.live.forget(phone);
        if platform == IOS {
            self.live.removed(device, Instant::now());
        }
    }

    fn look_live(&mut self, now: Instant) {
        self.live.looked(now);
        self.send_live_removals();
        let targets = self.live_targets();
        if targets
            .iter()
            .any(|target| !self.live.sent.contains_key(&target.phone))
        {
            self.live.pace.force();
        }
        let Some(pairings) = self.pairings() else {
            return;
        };
        let salt = zeroize::Zeroizing::new(pairings.collapse_salt.to_vec());
        let computer = pairings.computer_id;
        let chat_tag =
            |chat: &ChatRef| Some(collapse::collapse_tag(&salt, &computer, &subject_of(chat)));
        let crew_tag =
            |subject: &Subject| Some(collapse::collapse_tag(&salt, &computer, &subject.id()));
        let mut languages: Vec<Language> = Vec::new();
        for target in &targets {
            if !languages.contains(&target.view.language) {
                languages.push(target.view.language);
            }
        }
        let crew = self.shared.crews.view().ok();
        let accounts = self.shared.machine.known().unwrap_or_default();
        let is_split = accounts.iter().any(|account| !account.has_claude);
        let sources = Sources {
            entries: &self.pushes.entries,
            desk: self.desk.as_ref(),
            crew: crew.as_ref(),
            titles: self.shared.lists.titles(),
            machine: self.shared.machine.as_ref(),
            languages: &languages,
            chat_tag: &chat_tag,
            crew_tag: &crew_tag,
            is_told_to_all: false,
        };
        let told_to_all = Sources {
            is_told_to_all: true,
            ..sources
        };
        let mut stretch = std::mem::take(&mut self.live.stretch);
        // Until there was such an account, one phone was told what any other was.
        let before = self.live.stretch_told_to_all.take();
        let mut stretch_told_to_all = is_split.then(|| before.unwrap_or_else(|| stretch.clone()));
        let wall = wall_seconds();
        let ranked = gather(&sources, &mut stretch, now, wall);
        let ranked_told_to_all = stretch_told_to_all
            .as_mut()
            .map(|stretch| gather(&told_to_all, stretch, now, wall));
        let said = Said {
            active: !ranked.is_empty(),
            urgent: ranked.iter().any(|item| item.is_you),
        };
        let step = self.live.pace.decide(now, said.active, said.urgent);
        let prepared = match step {
            Step::Build {
                always,
                is_grace: false,
            } => {
                let name = crate::remote::computer_name(&self.shared.machine.name());
                let is_told_less = targets.iter().any(|target| !target.view.knows_codex);
                let less = ranked_told_to_all
                    .filter(|_| is_told_less)
                    .zip(stretch_told_to_all.as_ref())
                    .map(|(ranked, stretch)| prepare(ranked, &told_to_all, stretch, &name));
                Some((prepare(ranked, &sources, &stretch, &name), less, always))
            }
            _ => None,
        };
        self.live.stretch = stretch;
        self.live.stretch_told_to_all = stretch_told_to_all;
        match (step, prepared) {
            (Step::Done, _) => self.say_live(LivePhase::Done),
            (
                Step::Build {
                    always,
                    is_grace: true,
                },
                _,
            ) => {
                let said = Said {
                    active: true,
                    urgent: self.live.pace.said().urgent,
                };
                match self.live.last.clone() {
                    Some(last) => self.send_live(&last, said, always, now),
                    // Nothing built to say again: as if it went, so that the grace runs out.
                    None => self.live.pace.sent(now, said),
                }
            }
            (_, Some((all, less, always))) => self.read_live(all, less, said, always),
            _ => {}
        }
    }

    /// Reads where the listed conversations stand, then sends; `less` is what phones are told
    /// that do not hear of every account, where that is less.
    fn read_live(&mut self, all: Prepared, less: Option<Prepared>, said: Said, always: bool) {
        self.live.reading();
        let chats = Arc::clone(&self.shared.chats);
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let mut inputs = read(chats.as_ref(), all).await;
            if let Some(less) = less {
                inputs.told_to_all = Some(Box::new(read(chats.as_ref(), less).await));
            }
            let _ = internal.send(Internal::LiveRead {
                inputs: Box::new(inputs),
                said,
                always,
            });
        });
    }

    pub(super) fn on_live_read(&mut self, inputs: LiveInputs, said: Said, always: bool) {
        if self.may_send_live() {
            let now = Instant::now();
            self.send_live(&inputs, said, always, now);
            self.live.read_again(&inputs, now);
            self.live.last = Some(inputs);
        }
        self.live.read();
    }

    /// Says `phase`, with nothing at work, if anything was said to be: the computer is done,
    /// going to sleep, or phone remote control is being turned off.
    pub(super) fn say_live(&mut self, phase: LivePhase) {
        if !self.may_send_live() || !self.live.pace.said().active {
            return;
        }
        let name = crate::remote::computer_name(&self.shared.machine.name());
        let quiet = |stretch: &Stretch| LiveInputs::quiet(phase, &name, stretch);
        let mut inputs = quiet(&self.live.stretch);
        let less = self.live.stretch_told_to_all.as_ref();
        inputs.told_to_all = less.map(|stretch| Box::new(quiet(stretch)));
        self.send_live(&inputs, Said::default(), true, Instant::now());
        self.live.last = None;
    }

    fn send_live(&mut self, inputs: &LiveInputs, said: Said, always: bool, now: Instant) {
        let Some(computer) = self.pairings().map(|pairings| pairings.computer_id) else {
            return;
        };
        let targets = self.live_targets();
        let summaries: std::collections::HashMap<PhoneId, LiveSummary> = targets
            .iter()
            .map(|target| (target.phone, summarize(inputs, &target.view)))
            .collect();
        if !always && summaries == self.live.sent {
            self.live.pace.unchanged();
            return;
        }
        let wall = wall_seconds();
        // Phones that do not hear of every account go on their own: the server ends an activity
        // once nothing works that its phone is told of.
        let less = inputs.told_to_all.as_deref().map(LiveInputs::said);
        let mut phones = Vec::with_capacity(targets.len());
        let mut told_less = Vec::new();
        for target in &targets {
            let Some(summary) = summaries.get(&target.phone) else {
                continue;
            };
            // What works is of an account this phone does not hear of: that nothing does it is
            // told once, and no activity is begun to say so.
            let was_quiet = match self.live.sent.get(&target.phone) {
                Some(sent) => sent.p != LivePhase::Run,
                None => said.active,
            };
            if summary.p != LivePhase::Run && was_quiet {
                continue;
            }
            let mut sealed = summary.clone();
            sealed.t = wall;
            let told = if less.is_some() && !target.view.knows_codex {
                &mut told_less
            } else {
                &mut phones
            };
            match target.key.seal(computer, &sealed) {
                Ok(state) => told.push((target.device, Some(state))),
                Err(error) => tracing::warn!(%error, "a live activity summary could not be sealed"),
            }
        }
        self.live.sent = summaries;
        self.live.pace.sent(now, said);
        self.submit_live(said, phones);
        if let Some(less) = less {
            self.submit_live(less, told_less);
        }
    }

    fn send_live_removals(&mut self) {
        let removed = std::mem::take(&mut self.live.removed);
        if removed.is_empty() {
            return;
        }
        let phones = removed.into_iter().map(|device| (device, None)).collect();
        self.submit_live(self.live.pace.said(), phones);
    }

    fn submit_live(&mut self, said: Said, phones: Vec<(DeviceId, Option<String>)>) {
        let Some(computer) = self.pairings().map(|pairings| pairings.computer_id) else {
            return;
        };
        for chunk in phones.chunks(MAX_LIVE_PHONES) {
            let seq = self.live.next_seq(wall_millis());
            let submission =
                LiveSubmission::new(computer, seq, said.active, said.urgent, chunk.to_vec());
            tracing::debug!(
                phones = submission.phones.len(),
                bytes = submission.state_bytes(),
                active = said.active,
                urgent = said.urgent,
                "live activity summaries go out"
            );
            let server = Arc::clone(&self.server);
            let internal = self.internal.clone();
            tokio::spawn(async move {
                let result = server.live(submission).await;
                let _ = internal.send(Internal::LiveSent(result));
            });
        }
    }

    pub(super) fn on_live_sent(&mut self, result: Result<LiveAnswer, LiveRefusal>) {
        let refusal = match result {
            Ok(answer) => {
                let not_found = answer
                    .phones
                    .iter()
                    .filter(|phone| phone.result == "notFound")
                    .count();
                if not_found > 0 {
                    tracing::info!(
                        not_found,
                        "the server does not know phones a live activity summary was for"
                    );
                }
                return;
            }
            Err(refusal) => refusal,
        };
        tracing::info!(
            code = refusal.code(),
            "the server did not take the live activity summaries"
        );
        *self.live.refused.entry(refusal.code()).or_default() += 1;
        let wait = match refusal {
            LiveRefusal::Unsupported => UNSUPPORTED_FOR,
            LiveRefusal::Off(wait) | LiveRefusal::RateLimited(wait) => wait,
            LiveRefusal::ComputerIdTaken => TAKEN_FOR,
            LiveRefusal::Other => return,
        };
        self.live
            .pace
            .block(Instant::now() + wait.max(Duration::from_secs(1)));
    }

    /// The paired iPhones that may view, each as it is told.
    fn live_targets(&self) -> Vec<Target> {
        let Some(pairings) = self.pairings() else {
            return Vec::new();
        };
        self.rows
            .iter()
            .filter(|(_, row)| row.platform == IOS)
            .filter_map(|(phone, row)| {
                let keys = pairings.phones.get(phone)?;
                let capabilities = self.capabilities(*phone);
                if !capabilities.contains(PhoneCapability::View) {
                    return None;
                }
                let prefs = self
                    .shared
                    .notes
                    .prefs(*phone)
                    .unwrap_or_else(|| prefs_of(row));
                Some(Target {
                    phone: *phone,
                    device: keys.device,
                    key: LiveKey::derive(keys.push.current()),
                    view: PhoneView {
                        language: Language::of(Some(&prefs.language)),
                        is_detailed: prefs.is_detailed,
                        knows_codex: self.knows_codex(*phone),
                        capabilities,
                        cards: self.live.cards.of(*phone),
                    },
                })
            })
            .collect()
    }
}

/// `inputs` with where its conversations stand.
async fn read(chats: &dyn Chats, (mut inputs, reads): Prepared) -> LiveInputs {
    let mut states = Vec::with_capacity(reads.len());
    for chat in reads {
        states.push(match chat {
            Some(chat) => chats.current(&chat).await,
            None => None,
        });
    }
    complete(&mut inputs, &states);
    inputs
}

fn wall_seconds() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_second()).unwrap_or_default()
}

fn wall_millis() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap_or_default()
}
