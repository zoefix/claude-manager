//! [`PushMessage`]'s bytes: [`PushNotification`](super::PushNotification)'s eight fields, the
//! fallback line in its body, then fields from 0x80 up, which a reader of only the eight skips.
//!
//! Every field is checked on its own as strictly as before; one that fails makes the whole
//! notification unreadable. How fields combine is read leniently: a field that does not belong
//! to the kind is ignored, a kind that needs a card but names none reads as `NeedsYou`, and the
//! actions are cut down to what the kind and the detail allow.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cm_chat_proto::Provider;
use zeroize::Zeroizing;

use super::PushKey;
use super::crew::PushCrew;
use super::envelope::computer_of_collapse_id;
use super::fields::{
    ACCOUNT, ACTIONS, BODY, CARD, COLLAPSE_ID, COMMAND, COMPUTER, CONVERSATION, CREATED_AT, CUT,
    CUT_COMMAND, CUT_ERROR, CUT_EXPLANATION, CUT_LINE, CUT_QUESTION, CUT_TITLE, CUT_TOOL, ERROR,
    EXPLANATION, ID_LEN, KIND, KIND_CREW_GOAL, KIND_CREW_REPLY, KIND_CREW_TASK, KIND_CREW_WORKER,
    KIND_FAILED, KIND_FINISHED, KIND_NEEDS_YOU, KIND_QUOTA_REACHED, KIND_QUOTA_RESTORED,
    KIND_WITHDRAW, LINE, MESSAGE_FIELDS, NEED, NEED_APPROVAL, NEED_PLAN_REVIEW, NEED_QUESTION,
    PROVIDER, PROVIDER_CODEX, QUESTION, QUESTION_COUNT, QUOTA_UNTIL, QUOTA_WINDOW, TITLE, TOOL,
    WORDS,
};
use super::frame::{self, MAX_PADDED_LEN, PREFIX_LEN};
use super::limits::{
    MAX_CARD_ID_LEN, MAX_COMMAND_LEN, MAX_CONVERSATION_TITLE_LEN, MAX_CREW_ID_LEN, MAX_ERROR_LEN,
    MAX_EXPLANATION_LEN, MAX_FALLBACK_LEN, MAX_LINE_LEN, MAX_MEMBER_LEN, MAX_QUESTION_LEN,
    MAX_TOOL_LEN,
};
use super::message::{
    PushActions, PushMessage, PushMessageDetail, PushMessageKind, PushQuota, PushText,
};
use super::notification::{MAX_BODY_LEN, MAX_COLLAPSE_ID_LEN, MAX_TITLE_LEN};
use super::words;
use crate::api::{MAX_QUOTA_KIND_LEN, is_quota_kind};
use crate::codec::{FIELD_OVERHEAD, Field, Fields, Writer};
use crate::error::{Error, FormatError};
use crate::pairing::ComputerId;
use crate::text::{Text, check_text};

const fn field_len(value: usize) -> usize {
    FIELD_OVERHEAD + value
}

const fn larger(one: usize, other: usize) -> usize {
    if one > other { one } else { other }
}

// Only one kind of detail is ever there.
const MAX_DETAIL_LEN: usize = larger(
    larger(
        field_len(MAX_TOOL_LEN) + field_len(MAX_COMMAND_LEN) + field_len(MAX_EXPLANATION_LEN),
        field_len(1) + field_len(MAX_QUESTION_LEN),
    ),
    larger(field_len(MAX_ERROR_LEN), field_len(MAX_LINE_LEN)),
);
pub(super) const MAX_FIELDS_LEN: usize = field_len(1)
    + 3 * field_len(ID_LEN)
    + field_len(MAX_CONVERSATION_TITLE_LEN)
    + field_len(MAX_FALLBACK_LEN)
    + field_len(MAX_COLLAPSE_ID_LEN)
    + field_len(8)
    + field_len(1)
    + field_len(MAX_CARD_ID_LEN)
    + field_len(1)
    + field_len(2)
    + MAX_DETAIL_LEN
    + field_len(MAX_QUOTA_KIND_LEN)
    + field_len(8)
    + 3 * field_len(MAX_CREW_ID_LEN)
    + field_len(MAX_MEMBER_LEN)
    + field_len(1)
    + field_len(1);
// What is left is for the card's words by their codes, and for fields a newer computer adds.
const _: () = assert!(PREFIX_LEN + MAX_FIELDS_LEN <= MAX_PADDED_LEN);

impl PushMessageKind {
    fn codes(self) -> (u8, Option<u8>) {
        match self {
            Self::Approval => (KIND_NEEDS_YOU, Some(NEED_APPROVAL)),
            Self::Question => (KIND_NEEDS_YOU, Some(NEED_QUESTION)),
            Self::PlanReview => (KIND_NEEDS_YOU, Some(NEED_PLAN_REVIEW)),
            Self::NeedsYou => (KIND_NEEDS_YOU, None),
            Self::Finished => (KIND_FINISHED, None),
            Self::Failed => (KIND_FAILED, None),
            Self::Withdraw => (KIND_WITHDRAW, None),
            Self::QuotaReached => (KIND_QUOTA_REACHED, None),
            Self::QuotaRestored => (KIND_QUOTA_RESTORED, None),
            Self::CrewTask => (KIND_CREW_TASK, None),
            Self::CrewGoal => (KIND_CREW_GOAL, None),
            Self::CrewWorker => (KIND_CREW_WORKER, None),
            Self::CrewReply => (KIND_CREW_REPLY, None),
            Self::Other(code) => (code, None),
        }
    }

    fn read(kind: u8, need: Option<u8>, names_card: bool, crew: &PushCrew) -> Self {
        match (kind, need) {
            (KIND_NEEDS_YOU, Some(NEED_APPROVAL)) if names_card => Self::Approval,
            (KIND_NEEDS_YOU, Some(NEED_QUESTION)) if names_card => Self::Question,
            (KIND_NEEDS_YOU, Some(NEED_PLAN_REVIEW)) if names_card => Self::PlanReview,
            (KIND_NEEDS_YOU, _) => Self::NeedsYou,
            (KIND_FINISHED, _) => Self::Finished,
            (KIND_FAILED, _) => Self::Failed,
            (KIND_WITHDRAW, _) => Self::Withdraw,
            (KIND_QUOTA_REACHED, _) => Self::QuotaReached,
            (KIND_QUOTA_RESTORED, _) => Self::QuotaRestored,
            (other, _) => Self::of_crew(other, crew).unwrap_or(Self::Other(other)),
        }
    }
}

impl PushMessage {
    /// The text to hand the push service, at most [`MAX_PUSH_TEXT_LEN`](crate::MAX_PUSH_TEXT_LEN)
    /// bytes. Refused, naming the part at fault, when the message breaks a rule of the format.
    pub fn seal(&self, key: &PushKey) -> Result<String, Error> {
        let plaintext = self.encode()?;
        Ok(URL_SAFE_NO_PAD.encode(key.seal(&plaintext)?))
    }

    pub(crate) fn encode(&self) -> Result<Zeroizing<Vec<u8>>, FormatError> {
        self.check()?;
        frame::pad(&self.fields()?.into_bytes())
    }

    /// Whether one notification has room for all of it.
    pub(super) fn has_room(&self) -> bool {
        self.fields()
            .is_ok_and(|fields| PREFIX_LEN + fields.len() <= MAX_PADDED_LEN)
    }

    fn fields(&self) -> Result<Writer, FormatError> {
        let words = words::sealed(&self.words, self.detail.as_ref())?;
        let (kind, need) = self.kind.codes();
        let mut fields = Writer::with_capacity(MAX_FIELDS_LEN + field_len(words.len()));
        fields.field_u8(KIND, kind)?;
        fields.field(COMPUTER, self.computer.as_bytes())?;
        fields.field(ACCOUNT, &self.account)?;
        if let Some(conversation) = &self.conversation {
            fields.field(CONVERSATION, conversation)?;
        }
        fields.field(TITLE, self.title.text.as_bytes())?;
        fields.field(BODY, self.fallback.as_bytes())?;
        fields.field(COLLAPSE_ID, self.collapse_id.as_bytes())?;
        fields.field_u64(CREATED_AT, self.created_at_millis)?;
        if let Some(need) = need {
            fields.field_u8(NEED, need)?;
        }
        if let Some(card) = &self.card {
            fields.field(CARD, card.as_bytes())?;
        }
        if !self.actions.is_empty() {
            fields.field_u8(ACTIONS, self.actions.bits())?;
        }
        let cut = self.cut_marks();
        if cut != 0 {
            fields.field_u16(CUT, cut)?;
        }
        match &self.detail {
            None => {}
            Some(PushMessageDetail::Command {
                tool,
                command,
                explanation,
            }) => {
                write_text(&mut fields, TOOL, tool)?;
                write_text(&mut fields, COMMAND, command)?;
                write_text(&mut fields, EXPLANATION, explanation)?;
            }
            Some(PushMessageDetail::Question { count, first }) => {
                fields.field_u8(QUESTION_COUNT, *count)?;
                write_text(&mut fields, QUESTION, first)?;
            }
            Some(PushMessageDetail::Error { reason }) => write_text(&mut fields, ERROR, reason)?,
            Some(PushMessageDetail::Line { text }) => write_text(&mut fields, LINE, text)?,
        }
        if !words.is_empty() {
            fields.field(WORDS, &words)?;
        }
        if let Some(quota) = &self.quota {
            fields.field(QUOTA_WINDOW, quota.window.as_bytes())?;
            if let Some(until) = quota.until_millis {
                fields.field_u64(QUOTA_UNTIL, until)?;
            }
        }
        if let Some(crew) = &self.crew {
            crew.write(&mut fields)?;
        }
        match self.provider {
            Provider::Claude => {}
            Provider::Codex => fields.field_u8(PROVIDER, PROVIDER_CODEX)?,
            Provider::Unknown => return Err(FormatError::Value("the provider")),
        }
        Ok(fields)
    }

    fn cut_marks(&self) -> u16 {
        let mark = |text: &PushText, mark: u16| if text.is_cut { mark } else { 0 };
        let detail = match &self.detail {
            None => 0,
            Some(PushMessageDetail::Command {
                tool,
                command,
                explanation,
            }) => {
                mark(tool, CUT_TOOL)
                    | mark(command, CUT_COMMAND)
                    | mark(explanation, CUT_EXPLANATION)
            }
            Some(PushMessageDetail::Question { first, .. }) => mark(first, CUT_QUESTION),
            Some(PushMessageDetail::Error { reason }) => mark(reason, CUT_ERROR),
            Some(PushMessageDetail::Line { text }) => mark(text, CUT_LINE),
        };
        let crew = self.crew.as_ref().map_or(0, PushCrew::cut_mark);
        mark(&self.title, CUT_TITLE) | detail | crew
    }

    fn check(&self) -> Result<(), FormatError> {
        if matches!(self.kind, PushMessageKind::Other(code) if code <= KIND_CREW_REPLY) {
            return Err(FormatError::Value("the kind"));
        }
        check_text(
            &self.title.text,
            Text::Shown,
            MAX_CONVERSATION_TITLE_LEN,
            "the title",
        )?;
        check_text(
            &self.fallback,
            Text::Shown,
            MAX_FALLBACK_LEN,
            "the fallback",
        )?;
        if computer_of_collapse_id(&self.collapse_id)? != self.computer {
            return Err(FormatError::Value("the collapse id"));
        }
        if let Some(card) = &self.card {
            check_text(card, Text::Identifier, MAX_CARD_ID_LEN, "the card")?;
        }
        let card_fits = if self.kind.has_card() {
            self.card.is_some() && self.conversation.is_some()
        } else {
            self.card.is_none()
        };
        if !card_fits {
            return Err(FormatError::Value("the card"));
        }
        self.check_detail()?;
        match (&self.quota, self.kind.is_quota()) {
            (Some(quota), true) if is_quota_kind(&quota.window) => {}
            (None, false) => {}
            _ => return Err(FormatError::Value("the quota")),
        }
        match &self.crew {
            Some(crew) if crew.fits(self.kind) => crew.check()?,
            None if !self.kind.is_crew() => {}
            _ => return Err(FormatError::Value("the crew")),
        }
        if self.actions.within(self.ceiling()) != self.actions {
            return Err(FormatError::Value("the actions"));
        }
        Ok(())
    }

    fn check_detail(&self) -> Result<(), FormatError> {
        let Some(detail) = &self.detail else {
            return Ok(());
        };
        let shown = |text: &PushText, limit, what| check_text(&text.text, Text::Shown, limit, what);
        let said = |text: &PushText, limit, what| {
            if text.text.is_empty() {
                Err(FormatError::Value(what))
            } else {
                shown(text, limit, what)
            }
        };
        match (self.kind, detail) {
            (
                PushMessageKind::Approval,
                PushMessageDetail::Command {
                    tool,
                    command,
                    explanation,
                },
            ) => {
                shown(tool, MAX_TOOL_LEN, "the tool")?;
                said(command, MAX_COMMAND_LEN, "the command")?;
                shown(explanation, MAX_EXPLANATION_LEN, "the explanation")
            }
            (
                PushMessageKind::Question | PushMessageKind::CrewTask,
                PushMessageDetail::Question { count, first },
            ) => {
                if *count == 0 {
                    return Err(FormatError::Value("the question count"));
                }
                said(first, MAX_QUESTION_LEN, "the question")
            }
            (PushMessageKind::Failed, PushMessageDetail::Error { reason }) => {
                said(reason, MAX_ERROR_LEN, "the error")
            }
            (
                PushMessageKind::Finished | PushMessageKind::CrewReply,
                PushMessageDetail::Line { text },
            ) => said(text, MAX_LINE_LEN, "the line"),
            _ => Err(FormatError::Value("the detail")),
        }
    }

    pub(crate) fn decode(plaintext: &[u8]) -> Result<Self, FormatError> {
        let fields = Fields::parse(frame::unpad(plaintext)?, &MESSAGE_FIELDS)?;
        let code = fields.required(KIND, "the kind")?.u8()?;
        if code == 0 {
            return Err(FormatError::Value("the kind"));
        }
        let need = fields
            .optional(NEED, "the need")
            .map(Field::u8)
            .transpose()?;
        let conversation = fields
            .optional(CONVERSATION, "the conversation")
            .map(|field| field.array())
            .transpose()?;
        let card = fields
            .optional(CARD, "the card")
            .map(|field| field.text(Text::Identifier, MAX_CARD_ID_LEN))
            .transpose()?;
        let cut = fields
            .optional(CUT, "the cut marks")
            .map(Field::u16)
            .transpose()?
            .unwrap_or(0);
        let provider = match fields
            .optional(PROVIDER, "the provider")
            .map(Field::u8)
            .transpose()?
        {
            None => Provider::Claude,
            Some(PROVIDER_CODEX) => Provider::Codex,
            Some(_) => Provider::Unknown,
        };
        let crew = PushCrew::read(&fields, cut)?;
        let kind =
            PushMessageKind::read(code, need, card.is_some() && conversation.is_some(), &crew);
        let mut message = Self {
            kind,
            computer: ComputerId::from_bytes(fields.required(COMPUTER, "the computer")?.array()?),
            account: fields.required(ACCOUNT, "the account")?.array()?,
            conversation,
            provider,
            card: card.filter(|_| kind.has_card()),
            title: PushText {
                text: fields
                    .required(TITLE, "the title")?
                    .text(Text::Shown, MAX_TITLE_LEN)?,
                is_cut: cut & CUT_TITLE != 0,
            },
            detail: read_detail(&fields, kind, cut)?,
            words: Vec::new(),
            quota: read_quota(&fields, kind)?,
            crew: kind.is_crew().then_some(crew),
            actions: PushActions::NONE,
            fallback: fields
                .required(BODY, "the fallback")?
                .text(Text::Shown, MAX_BODY_LEN)?,
            collapse_id: fields
                .required(COLLAPSE_ID, "the collapse id")?
                .text(Text::Identifier, MAX_COLLAPSE_ID_LEN)?,
            created_at_millis: fields.required(CREATED_AT, "the creation time")?.u64()?,
        };
        let carried = fields
            .optional(ACTIONS, "the actions")
            .map(Field::u8)
            .transpose()?
            .map_or(PushActions::NONE, PushActions::from_bits);
        message.actions = carried.within(message.ceiling());
        if let Some(sealed) = fields.optional(WORDS, "the words") {
            message.words = words::opened(sealed.bytes(), message.detail.as_ref());
        }
        Ok(message)
    }
}

/// The window a quota notification names; ignored on any other kind, and absent when the
/// computer did not name one.
fn read_quota(
    fields: &Fields<'_>,
    kind: PushMessageKind,
) -> Result<Option<PushQuota>, FormatError> {
    let window = fields
        .optional(QUOTA_WINDOW, "the quota window")
        .map(|field| field.text(Text::Identifier, MAX_QUOTA_KIND_LEN))
        .transpose()?;
    if window
        .as_deref()
        .is_some_and(|window| !is_quota_kind(window))
    {
        return Err(FormatError::Value("the quota window"));
    }
    let until = fields
        .optional(QUOTA_UNTIL, "the quota reset")
        .map(Field::u64)
        .transpose()?;
    Ok(window
        .filter(|_| kind.is_quota())
        .map(|window| PushQuota::new(window, until)))
}

/// An empty text is left out; a reader takes a missing one for empty.
fn write_text(fields: &mut Writer, number: u8, text: &PushText) -> Result<(), FormatError> {
    if text.text.is_empty() {
        return Ok(());
    }
    fields.field(number, text.text.as_bytes())
}

/// Checks every detail field there is, then keeps the ones of `kind`.
fn read_detail(
    fields: &Fields<'_>,
    kind: PushMessageKind,
    cut: u16,
) -> Result<Option<PushMessageDetail>, FormatError> {
    let text = |number, what, limit, mark: u16| -> Result<Option<PushText>, FormatError> {
        let Some(field) = fields.optional(number, what) else {
            return Ok(None);
        };
        let text = field.text(Text::Shown, limit)?;
        if text.is_empty() {
            return Ok(None);
        }
        Ok(Some(PushText {
            text,
            is_cut: cut & mark != 0,
        }))
    };
    let tool = text(TOOL, "the tool", MAX_TOOL_LEN, CUT_TOOL)?;
    let command = text(COMMAND, "the command", MAX_COMMAND_LEN, CUT_COMMAND)?;
    let explanation = text(
        EXPLANATION,
        "the explanation",
        MAX_EXPLANATION_LEN,
        CUT_EXPLANATION,
    )?;
    let count = fields
        .optional(QUESTION_COUNT, "the question count")
        .map(Field::u8)
        .transpose()?;
    if count == Some(0) {
        return Err(FormatError::Value("the question count"));
    }
    let question = text(QUESTION, "the question", MAX_QUESTION_LEN, CUT_QUESTION)?;
    let error = text(ERROR, "the error", MAX_ERROR_LEN, CUT_ERROR)?;
    let line = text(LINE, "the line", MAX_LINE_LEN, CUT_LINE)?;
    Ok(match kind {
        PushMessageKind::Approval => command.map(|command| PushMessageDetail::Command {
            tool: tool.unwrap_or_default(),
            command,
            explanation: explanation.unwrap_or_default(),
        }),
        PushMessageKind::Question | PushMessageKind::CrewTask => count
            .zip(question)
            .map(|(count, first)| PushMessageDetail::Question { count, first }),
        PushMessageKind::Failed => error.map(|reason| PushMessageDetail::Error { reason }),
        PushMessageKind::Finished | PushMessageKind::CrewReply => {
            line.map(|text| PushMessageDetail::Line { text })
        }
        _ => None,
    })
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "quota_tests.rs"]
mod quota_tests;

#[cfg(test)]
#[path = "crew_tests.rs"]
mod crew_tests;

#[cfg(test)]
#[path = "provider_tests.rs"]
mod provider_tests;
