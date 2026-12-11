//! Why 協作 refused a request, as the computer's own page words it.

use super::words::words;

words! {
    /// Why 協作 refused a request, as the computer's own page words it.
    CrewRefusal {
        /// What the computer keeps of 協作 could not be read: nothing runs, nothing is lost.
        CrewUnreadable,
        /// A name is empty, too long or taken.
        Name,
        /// The member, or the project, works now.
        Working,
        /// The text looks like it holds a key, token or password.
        Secret,
        /// The lineup was decided already.
        Decided,
        Paused,
        NothingToLand,
        Git,
        /// The question was answered already.
        Answered,
        WorkerGone,
        /// Not as the task stands now.
        NotNow,
        QueueFull,
        Archived,
        /// A slash command goes to the conversation, at the computer.
        Command,
        /// Only the person at the computer may do it.
        NeedsPerson,
        Stopped,
        Empty,
        TooLong,
        TooMany,
        TooManyGoals,
        /// Control characters.
        Control,
        Range,
        Limit,
        Invalid,
        /// Pictures that were not kept any more.
        Gone,
        LeadAccount,
        EngineAccount,
        UnknownMember,
        NotTheProjects,
        NotShareable,
        /// `crew2`: the task is handed in and not merged yet: withdraw the hand-in first.
        HandedIn,
        /// `crew2`: the task has no hand-in to change.
        NoHandIn,
        /// `crew2`: the job or the watch has ended already.
        Ended,
        /// `crew2`: part of the job still runs: try again.
        Active,
        /// `crew4`: nobody owns the paths a question names: name a task, or ask 駕駛員.
        NoOwner,
        /// `crew4`: the paths name too much of the repository to find an owner.
        TooWide,
        /// `crew4`: the poster has as many open questions as it may.
        TooManyQuestions,
        /// `crew4`: the goal's board took as many posts this hour as it may.
        TooManyPosts,
        /// `crew4`: the thread holds no question a task could answer.
        NoQuestion,
        /// `crew4`: not the poster's to do.
        NotYours,
        /// `crew4`: the thread, or what it asked, is closed.
        Closed,
        /// Reserved: the task waits for its verifier's verdict. A merge says so as a `refused`
        /// merge whose `reason` is the computer's line for it, not as this refusal.
        Verifying,
        /// `crew.sendBack`: a comment marked unproven never goes back to its author. Any phone
        /// may meet it; one without `crew4` reads it as `unknown`.
        Unproven,
    }
}
