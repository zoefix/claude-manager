//! Field numbers and codes of a push plaintext. Fields 1 to 8 are [`PushNotification`]'s; those
//! from 0x80 up are [`PushMessage`]'s additions, which a reader of only the first eight skips.
//!
//! [`PushNotification`]: super::PushNotification
//! [`PushMessage`]: super::PushMessage

use crate::codec::IGNORABLE;

pub(super) const ID_LEN: usize = 16;

pub(super) const KIND: u8 = 1;
pub(super) const COMPUTER: u8 = 2;
pub(super) const ACCOUNT: u8 = 3;
pub(super) const CONVERSATION: u8 = 4;
pub(super) const TITLE: u8 = 5;
pub(super) const BODY: u8 = 6;
pub(super) const COLLAPSE_ID: u8 = 7;
pub(super) const CREATED_AT: u8 = 8;

pub(super) const NEED: u8 = IGNORABLE;
pub(super) const CARD: u8 = IGNORABLE | 1;
pub(super) const ACTIONS: u8 = IGNORABLE | 2;
pub(super) const CUT: u8 = IGNORABLE | 3;
pub(super) const TOOL: u8 = IGNORABLE | 4;
pub(super) const COMMAND: u8 = IGNORABLE | 5;
pub(super) const EXPLANATION: u8 = IGNORABLE | 6;
pub(super) const QUESTION_COUNT: u8 = IGNORABLE | 7;
pub(super) const QUESTION: u8 = IGNORABLE | 8;
pub(super) const ERROR: u8 = IGNORABLE | 9;
pub(super) const LINE: u8 = IGNORABLE | 10;
pub(super) const WORDS: u8 = IGNORABLE | 11;
// Room is left below for fields of the cards' kinds.
pub(super) const QUOTA_WINDOW: u8 = IGNORABLE | 0x10;
pub(super) const QUOTA_UNTIL: u8 = IGNORABLE | 0x11;
pub(super) const CREW_PROJECT: u8 = IGNORABLE | 0x20;
pub(super) const CREW_GOAL: u8 = IGNORABLE | 0x21;
pub(super) const CREW_TASK: u8 = IGNORABLE | 0x22;
pub(super) const CREW_MEMBER: u8 = IGNORABLE | 0x23;
pub(super) const CREW_NEED: u8 = IGNORABLE | 0x24;
pub(super) const PROVIDER: u8 = IGNORABLE | 0x30;

/// What a reader of only [`PushNotification`](super::PushNotification) knows.
pub(super) const NOTIFICATION_FIELDS: [u8; 8] = [
    KIND,
    COMPUTER,
    ACCOUNT,
    CONVERSATION,
    TITLE,
    BODY,
    COLLAPSE_ID,
    CREATED_AT,
];
pub(super) const MESSAGE_FIELDS: [u8; 28] = [
    KIND,
    COMPUTER,
    ACCOUNT,
    CONVERSATION,
    TITLE,
    BODY,
    COLLAPSE_ID,
    CREATED_AT,
    NEED,
    CARD,
    ACTIONS,
    CUT,
    TOOL,
    COMMAND,
    EXPLANATION,
    QUESTION_COUNT,
    QUESTION,
    ERROR,
    LINE,
    WORDS,
    QUOTA_WINDOW,
    QUOTA_UNTIL,
    CREW_PROJECT,
    CREW_GOAL,
    CREW_TASK,
    CREW_MEMBER,
    CREW_NEED,
    PROVIDER,
];

pub(super) const KIND_NEEDS_YOU: u8 = 1;
pub(super) const KIND_FINISHED: u8 = 2;
pub(super) const KIND_FAILED: u8 = 3;
pub(super) const KIND_WITHDRAW: u8 = 4;
pub(super) const KIND_QUOTA_REACHED: u8 = 5;
pub(super) const KIND_QUOTA_RESTORED: u8 = 6;
pub(super) const KIND_CREW_TASK: u8 = 7;
pub(super) const KIND_CREW_GOAL: u8 = 8;
pub(super) const KIND_CREW_WORKER: u8 = 9;
pub(super) const KIND_CREW_REPLY: u8 = 10;

pub(super) const NEED_APPROVAL: u8 = 1;
pub(super) const NEED_QUESTION: u8 = 2;
pub(super) const NEED_PLAN_REVIEW: u8 = 3;

/// Whose agent it is about; left out for Claude.
pub(super) const PROVIDER_CODEX: u8 = 1;

pub(super) const ACTION_ALLOW: u8 = 1;
pub(super) const ACTION_DENY: u8 = 1 << 1;

pub(super) const CUT_TITLE: u16 = 1;
pub(super) const CUT_TOOL: u16 = 1 << 1;
pub(super) const CUT_COMMAND: u16 = 1 << 2;
pub(super) const CUT_EXPLANATION: u16 = 1 << 3;
pub(super) const CUT_QUESTION: u16 = 1 << 4;
pub(super) const CUT_ERROR: u16 = 1 << 5;
pub(super) const CUT_LINE: u16 = 1 << 6;
pub(super) const CUT_MEMBER: u16 = 1 << 7;
