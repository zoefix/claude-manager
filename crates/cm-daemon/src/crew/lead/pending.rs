//! What waits to go into a goal's conversation besides its first message: the line a change of
//! leads begins with (or the brief a new conversation starts from), and the person's messages
//! that waited in the conversation it left, their pictures beside them (`pictures`). Kept on disk
//! (`files`) until the lead's Claude Code took each in, with how the goal stood, so that a daemon
//! that starts again goes on from there. The note of the conversion from the old 協作 is kept
//! with them until a turn read it: it goes in with the lead's instructions, never by itself.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use cm_model::{InstanceId, Provider};
use cm_proto::{CrewHandoverNote, TeamHandoverCause, TeamMemberName, TeamMemberRef};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::files::{self, Kind};
use super::pictures;
use crate::crew::engine::without_pictures;
use crate::team::live::images::Image;

/// The most a goal's waiting messages are read back.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// The person's messages one goal takes at most while nothing runs it.
pub(super) const MAX_QUEUED: usize = 32;
/// All that a goal carries from one conversation to the next: well under what is read back, as
/// JSON may write a byte as six.
const MAX_CARRIED_BYTES: usize = MAX_BYTES / 8;
const LEFT_OUT: &str = "[Claude Manager left out earlier messages of the user here: too many \
    waited. Ask the user what they said.]";
/// Begins the key of what a new conversation is told again (`Queued::told_again`).
const AGAIN_KEY: &str = "again-";
/// What the old 協作 kept as the daemon's own words, which its tasks' ends made stale.
const OLD_UPDATE: &str = "[Collaboration update]";

/// How a goal stood as its run last said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Stood {
    Running,
    Waiting,
}

/// Why the goal changes hands, until a lead takes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Handover {
    /// `None` where it leaves nobody: there is only something to go on with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) from: Option<Left>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) cause: Option<TeamHandoverCause>,
    /// A turn was under way: the next lead is told to go on.
    #[serde(default)]
    pub(super) is_interrupted: bool,
    /// The person's messages that turn was to answer: the next lead reads them in the
    /// conversation, unless that cannot come along.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) unanswered: Vec<String>,
    /// What the lead it leaves wrote for the next one, asked before a planned switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) note: Option<CrewHandoverNote>,
    /// The id of the lead card a planned switch goes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) to: Option<String>,
    /// The next accounts' agents found used up as well (`next_account`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) passed: Vec<TeamMemberRef>,
}

/// Why the goal's conversation is to be left for a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Anew {
    /// The person asked for it.
    Asked,
    /// Its record is too large to take up again.
    TooLarge,
    /// Its record grew past the size the person is warned at: it is left ahead.
    Large,
    /// The person cleared it, and nothing was said since: the one that goes on has no record.
    Cleared,
    /// It has no record to take up again.
    Missing,
}

impl Anew {
    pub(super) fn cause(self) -> TeamHandoverCause {
        match self {
            Self::Asked | Self::Cleared => TeamHandoverCause::StartedAnew,
            Self::TooLarge | Self::Large => TeamHandoverCause::RecordTooLarge,
            Self::Missing => TeamHandoverCause::RecordMissing,
        }
    }
}

impl Handover {
    /// It goes on in a new conversation, on the lead it was with.
    pub(super) fn is_anew(&self) -> bool {
        matches!(
            self.cause,
            Some(
                TeamHandoverCause::StartedAnew
                    | TeamHandoverCause::RecordTooLarge
                    | TeamHandoverCause::RecordMissing
            )
        )
    }
}

/// How large a conversation's record was when it was last read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Measured {
    pub(super) session: String,
    pub(super) bytes: u64,
}

/// The lead it leaves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Left {
    pub(super) account: InstanceId,
    /// Whose agent there it was.
    #[serde(default, skip_serializing_if = "Provider::is_claude")]
    pub(super) provider: Provider,
    /// Its card's name.
    pub(super) card: String,
    /// What the crew calls it.
    pub(super) name: String,
}

impl Left {
    pub(super) fn worker(&self) -> TeamMemberRef {
        TeamMemberRef::of(self.account, self.provider)
    }

    pub(super) fn named(&self) -> TeamMemberName {
        TeamMemberName {
            worker: self.worker(),
            name: self.name.clone(),
        }
    }
}

/// A message of the person's that waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "KeptMessage")]
pub(super) struct Queued {
    pub(super) key: String,
    pub(super) text: String,
    #[serde(flatten)]
    pub(super) pictures: Pictures,
    pub(super) at: Timestamp,
}

/// The pictures of a message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pictures {
    /// Their ids (`pictures`).
    #[serde(default, rename = "images", skip_serializing_if = "Vec::is_empty")]
    pub(super) ids: Vec<String>,
    /// How many could not be put in: the words go without.
    #[serde(default, rename = "lost", skip_serializing_if = "is_zero")]
    pub(super) lost: usize,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl Pictures {
    pub(super) fn of(ids: Vec<String>) -> Self {
        Self { ids, lost: 0 }
    }

    /// They did not attach.
    pub(super) fn lose(&mut self) {
        self.lost += std::mem::take(&mut self.ids).len();
    }
}

impl Queued {
    pub(super) fn new(key: String, text: String) -> Self {
        Self {
            key,
            text,
            pictures: Pictures::default(),
            at: Timestamp::now(),
        }
    }

    pub(super) fn with(self, pictures: Vec<String>) -> Self {
        Self {
            pictures: Pictures::of(pictures),
            ..self
        }
    }

    /// One whose own key is not known.
    pub(super) fn of(text: String) -> Self {
        Self::new(uuid::Uuid::new_v4().simple().to_string(), text)
    }

    /// What a turn cut short was to answer, for a conversation that has none of it.
    pub(super) fn told_again(text: String) -> Self {
        let own = Self::of(text);
        Self {
            key: format!("{AGAIN_KEY}{}", own.key),
            ..own
        }
    }
}

/// As it is read back; the old 協作 kept the words alone.
#[derive(Deserialize)]
#[serde(untagged)]
enum KeptMessage {
    Words(String),
    Message {
        key: String,
        text: String,
        #[serde(flatten)]
        pictures: Pictures,
        at: Timestamp,
    },
}

impl From<KeptMessage> for Queued {
    fn from(kept: KeptMessage) -> Self {
        match kept {
            KeptMessage::Words(text) => Self::of(text),
            KeptMessage::Message {
                key,
                text,
                pictures,
                at,
            } => Self {
                key,
                text,
                pictures,
                at,
            },
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pending {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) line: Option<String>,
    /// `line` is the brief of a new conversation that never took it: nothing of it was
    /// written, so it starts again under the same id.
    #[serde(default)]
    pub(super) is_fresh: bool,
    /// `line` goes only along with something else: no turn was cut short, or the person stopped
    /// that one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) is_quiet: bool,
    /// The conversion's note, until a turn read it in the instructions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) note: Option<String>,
    /// The pictures of the goal's first message, while that waits (`files`).
    #[serde(default)]
    pub(super) first: Pictures,
    /// The person's messages, oldest first.
    #[serde(default)]
    pub(super) queued: Vec<Queued>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) stood: Option<Stood>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) handover: Option<Handover>,
    /// The person stopped the goal: its news waits for their next word.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) is_held: bool,
    /// A new conversation is to take this one's place, until a lead starts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) anew: Option<Anew>,
    /// The record last read, once large: gone by when it can't be read as a lead takes the goal
    /// up, its Linux not running yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) record: Option<Measured>,
}

/// What of it goes into the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum What {
    /// The goal's first message.
    First,
    /// What a change of leads begins with.
    Line,
    /// The person's message of that key.
    Said(String),
}

/// One thing to put in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Waiting {
    pub(super) what: What,
    pub(super) text: String,
    pub(super) pictures: Pictures,
    /// When the person sent it, where that is known.
    pub(super) at: Option<Timestamp>,
}

impl Waiting {
    /// The words to send, which say what is missing; `lost` beyond what it knows of.
    pub(super) fn words(&self, lost: usize) -> String {
        without_pictures(&self.text, self.pictures.lost + lost)
    }
}

impl Pending {
    /// What goes in, in order, after the goal's first message (`first`). A quiet line goes along
    /// with what the person said, or (`goes_along`) with something else that goes in.
    pub(super) fn waiting(&self, first: Option<String>, goes_along: bool) -> Vec<Waiting> {
        let first = first.map(|text| Waiting {
            what: What::First,
            text,
            pictures: self.first.clone(),
            at: None,
        });
        let line = self
            .line
            .clone()
            .filter(|_| !self.is_quiet || goes_along || !self.queued.is_empty());
        let line = line.map(|text| Waiting {
            what: What::Line,
            text,
            pictures: Pictures::default(),
            at: None,
        });
        let said = self.queued.iter().map(|queued| Waiting {
            what: What::Said(queued.key.clone()),
            text: queued.text.clone(),
            pictures: queued.pictures.clone(),
            at: Some(queued.at),
        });
        first.into_iter().chain(line).chain(said).collect()
    }

    /// A change of leads begins with `line` now, in place of one that never went in.
    pub(super) fn begin_with(&mut self, line: String, is_fresh: bool, is_quiet: bool) {
        self.line = Some(line);
        self.is_fresh = is_fresh;
        self.is_quiet = is_quiet;
    }

    /// The person stopped the turn the next lead was to go on with, and what that one was to
    /// answer. The brief of a new conversation, which knows nothing else, goes along with what
    /// comes next.
    pub(super) fn stop_going_on(&mut self) {
        self.handover = None;
        self.queued
            .retain(|queued| !queued.key.starts_with(AGAIN_KEY));
        if self.is_fresh {
            self.is_quiet = true;
        } else {
            self.line = None;
        }
    }

    /// The person's `messages` wait before all others.
    pub(super) fn carry_first(&mut self, messages: impl IntoIterator<Item = Queued>) {
        let later = std::mem::take(&mut self.queued);
        self.carry(messages.into_iter().chain(later));
    }

    /// The person's `messages` wait too.
    pub(super) fn carry(&mut self, messages: impl IntoIterator<Item = Queued>) {
        self.queued.extend(messages);
        let mut left = MAX_CARRIED_BYTES;
        let kept = self
            .queued
            .iter()
            .rev()
            .take_while(|queued| {
                let fits = queued.text.len() <= left;
                left = left.saturating_sub(queued.text.len());
                fits
            })
            .count();
        let extra = self.queued.len() - kept;
        if extra > 0 {
            tracing::warn!(
                extra,
                "waiting messages too long to carry along are left out"
            );
            self.queued.drain(..extra);
            self.queued.insert(0, Queued::of(LEFT_OUT.to_owned()));
        }
    }

    /// `what` went in.
    pub(super) fn took(&mut self, what: &What) {
        match what {
            What::First => self.first = Pictures::default(),
            What::Line => {
                self.line = None;
                self.is_fresh = false;
                self.is_quiet = false;
            }
            What::Said(key) => self.queued.retain(|queued| queued.key != *key),
        }
    }

    /// The pictures of `what` did not attach: its words go alone.
    pub(super) fn lose_pictures(&mut self, what: &What) {
        match what {
            What::First => self.first.lose(),
            What::Line => {}
            What::Said(key) => {
                if let Some(said) = self.queued.iter_mut().find(|queued| queued.key == *key) {
                    said.pictures.lose();
                }
            }
        }
    }

    /// The ids of every picture it names.
    pub(super) fn pictures(&self) -> HashSet<String> {
        self.queued
            .iter()
            .map(|queued| &queued.pictures)
            .chain([&self.first])
            .flat_map(|pictures| pictures.ids.iter().cloned())
            .collect()
    }

    fn without_old_updates(mut self) -> Self {
        self.queued
            .retain(|queued| !queued.text.starts_with(OLD_UPDATE));
        self
    }
}

/// What waits for `goal`. Blocking.
pub(super) fn read(folder: &Path, goal: &str) -> Pending {
    let Some(bytes) = files::read(folder, goal, Kind::Next, MAX_BYTES) else {
        return Pending::default();
    };
    serde_json::from_slice::<Pending>(&bytes)
        .map(Pending::without_old_updates)
        .unwrap_or_else(|error| {
            tracing::warn!(goal, category = ?error.classify(), "a goal's waiting messages can't be read; they are left out");
            Pending::default()
        })
}

/// Keeps `pending` for `goal`, removing the file once nothing waits. Blocking.
fn store(folder: &Path, goal: &str, pending: &Pending) -> std::io::Result<()> {
    if *pending == Pending::default() {
        files::forget(folder, goal, Kind::Next);
        return Ok(());
    }
    let bytes = serde_json::to_vec(pending).map_err(std::io::Error::other)?;
    files::keep(folder, goal, Kind::Next, &bytes)
}

fn keep(folder: &Path, goal: &str, pending: &Pending) -> bool {
    let kept = store(folder, goal, pending);
    if let Err(error) = &kept {
        tracing::warn!(goal, kind = ?error.kind(), "could not keep a goal's waiting messages");
    }
    kept.is_ok()
}

/// What became of a message said to a goal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    Kept,
    /// It waits already, by its key.
    Known,
    Full,
}

fn bytes_of(images: &[Image]) -> Vec<Arc<Vec<u8>>> {
    images
        .iter()
        .map(|image| Arc::clone(&image.bytes))
        .collect()
}

/// `message` with `images` waits for `goal` from now on, unless it does or too much does.
/// Blocking.
pub(super) fn say(
    folder: &Path,
    goal: &str,
    message: Queued,
    images: &[Image],
) -> std::io::Result<Said> {
    let mut pending = read(folder, goal);
    if pending.queued.iter().any(|known| known.key == message.key) {
        return Ok(Said::Known);
    }
    if pending.queued.len() >= MAX_QUEUED {
        return Ok(Said::Full);
    }
    let Some(ids) = pictures::keep(folder, goal, &bytes_of(images))? else {
        return Ok(Said::Full);
    };
    pending.queued.push(message.with(ids.clone()));
    match store(folder, goal, &pending) {
        Ok(()) => Ok(Said::Kept),
        Err(error) => {
            pictures::forget(folder, goal, &ids);
            Err(error)
        }
    }
}

/// `goal` begins with `text` and `images`; false when there is no room for them. Blocking.
pub(super) fn begin(
    folder: &Path,
    goal: &str,
    text: &str,
    images: &[Image],
) -> std::io::Result<bool> {
    let Some(ids) = pictures::keep(folder, goal, &bytes_of(images))? else {
        return Ok(false);
    };
    if !ids.is_empty() {
        let mut pending = read(folder, goal);
        pending.first = Pictures::of(ids);
        store(folder, goal, &pending)?;
    }
    files::keep(folder, goal, Kind::First, text.as_bytes())?;
    Ok(true)
}

/// Changes what waits for `goal` as `edit` does; nothing is written when that changes nothing.
/// Blocking.
pub(super) fn change(folder: &Path, goal: &str, edit: impl FnOnce(&mut Pending)) {
    let before = read(folder, goal);
    let mut after = before.clone();
    edit(&mut after);
    if after != before && keep(folder, goal, &after) {
        let left = after.pictures();
        let gone = before.pictures();
        pictures::forget(folder, goal, gone.difference(&left));
    }
}

/// Removes the pictures no message of `goal` names. Blocking.
pub(super) fn sweep(folder: &Path, goal: &str) {
    pictures::keep_only(folder, goal, &read(folder, goal).pictures());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(pending: &Pending, goes_along: bool) -> Vec<String> {
        let waiting = pending.waiting(None, goes_along).into_iter();
        waiting.map(|waiting| waiting.text).collect()
    }

    fn image() -> Image {
        Image {
            media_type: "image/gif",
            extension: "gif",
            bytes: Arc::new(vec![1, 2, 3]),
            view: cm_proto::TeamImage {
                media_type: "image/gif".into(),
                width: None,
                height: None,
                thumbnail: None,
            },
        }
    }

    #[test]
    fn waiting_messages_are_kept_until_each_went_in() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        let mut pending = Pending::default();
        pending.begin_with("[Pilot handed over] Continue.".into(), false, false);
        pending.note = Some("The old tasks stopped.".into());
        pending.carry([Queued::new("k1".into(), "Also check Safari".into())]);
        keep(&folder, "oabc12", &pending);
        let read_back = read(&folder, "oabc12");
        assert_eq!(read_back, pending);
        assert_eq!(
            texts(&read_back, false),
            ["[Pilot handed over] Continue.", "Also check Safari"],
            "the note is no message"
        );
        pending.begin_with("A brief".into(), true, false);
        assert_eq!(
            texts(&pending, false)[0],
            "A brief",
            "a new line takes the old one's place"
        );
        pending.took(&What::Line);
        assert!(!pending.is_fresh);
        pending.took(&What::Said("k1".into()));
        assert!(texts(&pending, true).is_empty());
        pending.note = None;
        keep(&folder, "oabc12", &pending);
        assert!(!folder.join("oabc12.next").exists(), "nothing waits");
    }

    #[test]
    fn a_quiet_line_only_goes_along() {
        let mut pending = Pending::default();
        pending.begin_with("A brief".into(), true, true);
        assert!(texts(&pending, false).is_empty());
        assert_eq!(texts(&pending, true), ["A brief"]);
        pending.carry([Queued::new("k1".into(), "How far is it?".into())]);
        assert_eq!(texts(&pending, false), ["A brief", "How far is it?"]);
    }

    #[test]
    fn a_turn_the_person_stopped_is_left_alone_and_a_brief_goes_along() {
        let mut pending = Pending {
            handover: Some(Handover {
                is_interrupted: true,
                ..Handover::default()
            }),
            ..Pending::default()
        };
        pending.begin_with("[Pilot taken up again] Continue.".into(), false, false);
        pending.stop_going_on();
        assert_eq!(pending, Pending::default());
        pending.begin_with("A brief".into(), true, false);
        pending.carry_first([Queued::told_again("How far is it?".into())]);
        assert_eq!(texts(&pending, false), ["A brief", "How far is it?"]);
        pending.stop_going_on();
        assert!(
            texts(&pending, false).is_empty(),
            "nothing begins by itself"
        );
        pending.carry([Queued::new("k1".into(), "And Safari?".into())]);
        pending.stop_going_on();
        assert_eq!(texts(&pending, false), ["A brief", "And Safari?"]);
    }

    #[test]
    fn pictures_stay_with_their_message_and_go_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        assert!(begin(&folder, "oabc12", "", &[image()]).unwrap());
        let message = Queued::new("k1".into(), "Look".into());
        let said = super::say(&folder, "oabc12", message, &[image(), image()]).unwrap();
        assert_eq!(said, Said::Kept);
        let kept = read(&folder, "oabc12");
        assert_eq!(kept.pictures().len(), 3, "read back");
        let [first, look] = &kept.waiting(Some(String::new()), false)[..] else {
            panic!("two wait");
        };
        assert_eq!((first.pictures.ids.len(), look.pictures.ids.len()), (1, 2));
        let there = |id: &String| pictures::read(&folder, "oabc12", id).is_some();
        assert!(kept.pictures().iter().all(there));
        // They did not attach: the words say so, and the files go.
        change(&folder, "oabc12", |pending| {
            pending.lose_pictures(&What::Said("k1".into()));
        });
        let words = read(&folder, "oabc12").waiting(None, false)[0].words(0);
        assert!(words.starts_with("Look\n\n[2 pictures"), "{words}");
        assert!(!look.pictures.ids.iter().any(there));
        assert!(first.pictures.ids.iter().all(there));
        change(&folder, "oabc12", |pending| pending.took(&What::First));
        assert!(!first.pictures.ids.iter().any(there));
        // One that was not kept in the end.
        pictures::keep(&folder, "oabc12", &bytes_of(&[image()])).unwrap();
        sweep(&folder, "oabc12");
        assert!(pictures::goals(&folder).is_empty());
    }

    #[test]
    fn how_the_goal_stood_is_kept_with_its_handover() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        let handover = Handover {
            from: Some(Left {
                account: InstanceId::generate(),
                provider: Provider::Claude,
                card: "駕駛員".into(),
                name: "Work".into(),
            }),
            cause: Some(TeamHandoverCause::FiveHourLimit),
            is_interrupted: true,
            unanswered: vec!["And Safari?".into()],
            note: Some(CrewHandoverNote {
                text: "The login form is half done.".into(),
                by: "駕駛員".into(),
                at: jiff::Timestamp::UNIX_EPOCH,
                cause: TeamHandoverCause::NearlyFull,
            }),
            to: Some("mpers1".into()),
            passed: vec![TeamMemberRef::Codex(InstanceId::generate())],
        };
        change(&folder, "oabc12", |pending| {
            pending.stood = Some(Stood::Waiting);
            pending.handover = Some(handover.clone());
        });
        let kept = read(&folder, "oabc12");
        assert_eq!(
            (kept.stood, kept.handover),
            (Some(Stood::Waiting), Some(handover))
        );
        change(&folder, "oabc12", |pending| *pending = Pending::default());
        assert!(!folder.join("oabc12.next").exists());
    }

    /// A file from before an account could have more than Claude reads as it did.
    #[test]
    fn the_lead_it_leaves_says_whose_agent_it_was_unless_that_is_claudes() {
        let account = InstanceId::generate();
        let left = |provider| Left {
            account,
            provider,
            card: "駕駛員".into(),
            name: "Work".into(),
        };
        let before = serde_json::json!({ "account": account, "card": "駕駛員", "name": "Work" });
        let claude = left(Provider::Claude);
        assert_eq!(serde_json::to_value(&claude).unwrap(), before);
        assert_eq!(serde_json::from_value::<Left>(before).unwrap(), claude);
        assert_eq!(claude.worker(), TeamMemberRef::Account(account));

        let codex = left(Provider::Codex);
        let kept = serde_json::to_value(&codex).unwrap();
        assert_eq!(kept["provider"], "codex");
        assert_eq!(serde_json::from_value::<Left>(kept).unwrap(), codex);
        assert_eq!(codex.worker(), TeamMemberRef::Codex(account));
    }

    #[test]
    fn carries_every_message_and_says_so_when_they_are_too_long() {
        let mut pending = Pending::default();
        pending.carry((0..40).map(|index| Queued::of(format!("m{index}"))));
        assert_eq!(pending.queued.len(), 40, "none is dropped for their number");
        assert_eq!(pending.queued[0].text, "m0");

        let long = "x".repeat(MAX_CARRIED_BYTES / 2);
        pending.carry([Queued::of(long.clone()), Queued::of(long.clone())]);
        let texts: Vec<&str> = pending.queued.iter().map(|one| one.text.as_str()).collect();
        assert_eq!(texts, [LEFT_OUT, &long, &long]);
        let bytes = serde_json::to_vec(&pending).unwrap().len();
        assert!(bytes < MAX_BYTES, "{bytes}");
    }

    #[test]
    fn a_message_said_is_kept_once_by_its_key_while_there_is_room() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        let say = |key: &str| {
            let message = Queued::new(key.into(), format!("words of {key}"));
            super::say(&folder, "oabc12", message, &[]).unwrap()
        };
        assert_eq!(say("k0"), Said::Kept);
        assert_eq!(say("k0"), Said::Known);
        for index in 1..MAX_QUEUED {
            assert_eq!(say(&format!("k{index}")), Said::Kept);
        }
        assert_eq!(say("late"), Said::Full);
        change(&folder, "oabc12", |pending| {
            pending.took(&What::Said("k0".into()));
        });
        assert_eq!(say("late"), Said::Kept, "refused as full, it was not taken");
    }

    #[test]
    fn a_new_conversation_asked_for_and_the_record_read_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        let record = Measured {
            session: "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f".into(),
            bytes: 3_600_000_000,
        };
        change(&folder, "oabc12", |pending| {
            pending.anew = Some(Anew::TooLarge);
            pending.record = Some(record.clone());
        });
        let kept = read(&folder, "oabc12");
        assert_eq!(
            (kept.anew, kept.record),
            (Some(Anew::TooLarge), Some(record))
        );
        for (why, cause, kept) in [
            (Anew::Asked, TeamHandoverCause::StartedAnew, "asked"),
            (Anew::Cleared, TeamHandoverCause::StartedAnew, "cleared"),
            (Anew::Large, TeamHandoverCause::RecordTooLarge, "large"),
            (Anew::Missing, TeamHandoverCause::RecordMissing, "missing"),
        ] {
            assert_eq!(why.cause(), cause);
            assert_eq!(serde_json::to_value(why).unwrap(), kept);
        }
    }

    #[test]
    fn what_the_old_collaboration_still_had_to_say_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        let old = br#"{"isFresh":false,"queued":["[Collaboration update] paused","And Safari?"]}"#;
        files::keep(&folder, "oabc12", Kind::Next, old).unwrap();
        assert_eq!(texts(&read(&folder, "oabc12"), false), ["And Safari?"]);
    }
}
