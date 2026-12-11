//! What a notification of 協作 is about: which task or goal, whose, and what it waits for.

use super::fields::{
    CREW_GOAL, CREW_MEMBER, CREW_NEED, CREW_PROJECT, CREW_TASK, CUT_MEMBER, KIND_CREW_GOAL,
    KIND_CREW_REPLY, KIND_CREW_TASK, KIND_CREW_WORKER,
};
use super::limits::{MAX_CREW_ID_LEN, MAX_MEMBER_LEN};
use super::message::{PushMessageKind, PushText};
use crate::codec::{Field, Fields, Writer};
use crate::error::FormatError;
use crate::text::{Text, check_text};

/// Not detail: it is what the notification is about, so it comes whatever the phone's
/// preferences. A question's own words are detail.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PushCrew {
    /// Ids of 協作's own, for the phone to open what it is about.
    pub project: Option<String>,
    pub goal: Option<String>,
    pub task: Option<String>,
    /// The member card that does the task.
    pub member: Option<PushText>,
    pub need: Option<PushCrewNeed>,
}

impl PushCrew {
    /// The goal and, with a task's notification, the task.
    pub(super) fn of(
        project: Option<&str>,
        goal: Option<&str>,
        task: Option<&str>,
        member: Option<PushText>,
        need: Option<PushCrewNeed>,
    ) -> Self {
        Self {
            project: project.map(str::to_owned),
            goal: goal.map(str::to_owned),
            task: task.map(str::to_owned),
            member,
            need,
        }
    }

    /// Whether it names what `kind` is about.
    pub(super) fn fits(&self, kind: PushMessageKind) -> bool {
        match kind {
            PushMessageKind::CrewTask => self.goal.is_some() && self.task.is_some(),
            PushMessageKind::CrewGoal | PushMessageKind::CrewReply => self.goal.is_some(),
            PushMessageKind::CrewWorker => true,
            _ => false,
        }
    }

    pub(super) fn check(&self) -> Result<(), FormatError> {
        for id in [&self.project, &self.goal, &self.task]
            .into_iter()
            .flatten()
        {
            check_text(id, Text::Identifier, MAX_CREW_ID_LEN, "a crew id")?;
        }
        if let Some(member) = &self.member {
            check_text(&member.text, Text::Shown, MAX_MEMBER_LEN, "the member")?;
        }
        match self.need {
            Some(PushCrewNeed::Other(code)) if PushCrewNeed::of_code(code).is_known() => {
                Err(FormatError::Value("the crew need"))
            }
            _ => Ok(()),
        }
    }

    pub(super) fn cut_mark(&self) -> u16 {
        match &self.member {
            Some(member) if member.is_cut => CUT_MEMBER,
            _ => 0,
        }
    }

    pub(super) fn write(&self, fields: &mut Writer) -> Result<(), FormatError> {
        for (number, id) in [
            (CREW_PROJECT, &self.project),
            (CREW_GOAL, &self.goal),
            (CREW_TASK, &self.task),
        ] {
            if let Some(id) = id {
                fields.field(number, id.as_bytes())?;
            }
        }
        if let Some(member) = self
            .member
            .as_ref()
            .filter(|member| !member.text.is_empty())
        {
            fields.field(CREW_MEMBER, member.text.as_bytes())?;
        }
        match self.need {
            Some(need) => fields.field_u8(CREW_NEED, need.code()),
            None => Ok(()),
        }
    }

    /// Checks every field there is; whether they belong to the kind is the reader's to say.
    pub(super) fn read(fields: &Fields<'_>, cut: u16) -> Result<Self, FormatError> {
        let id = |number| {
            fields
                .optional(number, "a crew id")
                .map(|field| field.text(Text::Identifier, MAX_CREW_ID_LEN))
                .transpose()
        };
        Ok(Self {
            project: id(CREW_PROJECT)?,
            goal: id(CREW_GOAL)?,
            task: id(CREW_TASK)?,
            member: fields
                .optional(CREW_MEMBER, "the member")
                .map(|field| field.text(Text::Shown, MAX_MEMBER_LEN))
                .transpose()?
                .filter(|text| !text.is_empty())
                .map(|text| PushText {
                    text,
                    is_cut: cut & CUT_MEMBER != 0,
                }),
            need: fields
                .optional(CREW_NEED, "the crew need")
                .map(Field::u8)
                .transpose()?
                .map(PushCrewNeed::of_code),
        })
    }
}

/// What a notification of 協作 waits for the person to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PushCrewNeed {
    /// A member's question.
    Question,
    /// The task's worker cannot work until the person does something, such as signing it in.
    Worker,
    /// The task's account needs a folder from the person.
    TaskFolder,
    /// A goal: agree to land it.
    AskFirst,
    /// A goal's terminal stands at a menu: only at the computer.
    Menu,
    /// A goal's lead needs Claude Code authorized once: only at the computer.
    Authorize,
    /// A goal's lead needs a folder from the person.
    GoalFolder,
    /// No lead can take the goal.
    NoLead,
    /// Landing a goal stopped at something only the person can clear.
    Landing,
    /// A worker, altogether.
    SignedOut,
    ProgramMissing,
    VersionNotAllowed,
    NeedsAuthorization,
    CannotStart,
    /// What the computer's third phone version added, to word a goal's notification as the
    /// computer does; an older phone reads each as `Other`, and words it as any need. Another
    /// goal's 駕駛員 opened this goal.
    NewGoal,
    /// A question of 駕駛員's with a due time: it is soon, or past.
    AskDueSoon,
    AskOverdue,
    /// A question card waits in 駕駛員's conversation.
    Card,
    /// A task's report has a line for the person.
    Report,
    /// A lineup waits for the person.
    Lineup,
    /// `crew4`: a thread of the goal's board is handed to the person to decide.
    Thread,
    /// One a newer computer added, by its code.
    Other(u8),
}

const NEEDS: [PushCrewNeed; 21] = [
    PushCrewNeed::Question,
    PushCrewNeed::Worker,
    PushCrewNeed::TaskFolder,
    PushCrewNeed::AskFirst,
    PushCrewNeed::Menu,
    PushCrewNeed::Authorize,
    PushCrewNeed::GoalFolder,
    PushCrewNeed::NoLead,
    PushCrewNeed::Landing,
    PushCrewNeed::SignedOut,
    PushCrewNeed::ProgramMissing,
    PushCrewNeed::VersionNotAllowed,
    PushCrewNeed::NeedsAuthorization,
    PushCrewNeed::CannotStart,
    PushCrewNeed::NewGoal,
    PushCrewNeed::AskDueSoon,
    PushCrewNeed::AskOverdue,
    PushCrewNeed::Card,
    PushCrewNeed::Report,
    PushCrewNeed::Lineup,
    PushCrewNeed::Thread,
];

impl PushCrewNeed {
    /// 1 and up, in the order of [`NEEDS`].
    fn code(self) -> u8 {
        match self {
            Self::Other(code) => code,
            known => NEEDS
                .iter()
                .position(|need| *need == known)
                .and_then(|at| u8::try_from(at + 1).ok())
                .unwrap_or_default(),
        }
    }

    fn of_code(code: u8) -> Self {
        usize::from(code)
            .checked_sub(1)
            .and_then(|at| NEEDS.get(at))
            .copied()
            .unwrap_or(Self::Other(code))
    }

    fn is_known(self) -> bool {
        !matches!(self, Self::Other(_))
    }
}

impl PushMessageKind {
    /// Whether a notification of this kind is about 協作.
    pub fn is_crew(self) -> bool {
        matches!(
            self,
            Self::CrewTask | Self::CrewGoal | Self::CrewWorker | Self::CrewReply
        )
    }

    /// The kind of 協作 with that code, unless what it needs is not there.
    pub(super) fn of_crew(code: u8, crew: &PushCrew) -> Option<Self> {
        let kind = match code {
            KIND_CREW_TASK => Self::CrewTask,
            KIND_CREW_GOAL => Self::CrewGoal,
            KIND_CREW_WORKER => Self::CrewWorker,
            KIND_CREW_REPLY => Self::CrewReply,
            _ => return None,
        };
        crew.fits(kind).then_some(kind)
    }
}
