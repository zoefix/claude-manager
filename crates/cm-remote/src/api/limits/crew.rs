//! What the computer's second phone version added to 協作: how much its new lists, pages and
//! texts hold. The pages themselves keep to [`CREW_PAGE_BYTES`](super::CREW_PAGE_BYTES).

/// Questions of one goal's 駕駛員 a goal carries, the oldest first.
pub const MAX_CREW_ASKS: usize = 20;
/// One of those questions' text as a goal carries it, and each of its options: the computer's
/// own limit on an option is 100 characters.
pub const CREW_ASK_BYTES: usize = 1024;
pub const CREW_ASK_OPTION_BYTES: usize = 400;
/// Options of one question of 駕駛員's.
pub const MAX_CREW_ASK_OPTIONS: usize = 4;
/// Things that wait for the person `crew.inbox` gives of one project.
pub const MAX_CREW_INBOX: usize = 100;
/// Entries of each list of `crew.digest`.
pub const MAX_CREW_DIGEST_ENTRIES: usize = 200;
/// Tasks one `crew.batch` takes.
pub const MAX_CREW_BATCH: usize = 200;
/// Tasks a wait names as holding what it waits for.
pub const MAX_CREW_HOLDERS: usize = 20;
/// Paths of a task's scope, tasks it overlaps and files it changed outside its scope.
pub const MAX_CREW_SCOPE: usize = 20;
/// A path of those, relative to the repository.
pub const CREW_PATH_BYTES: usize = 512;
/// Characters of a command a phone is shown whole: one longer is cut, and then not approved
/// on a phone (`CrewCommandText::is_cut`).
pub const MAX_CREW_COMMAND_CHARS: usize = 1000;
/// Commands members may run themselves that a project lists.
pub const MAX_CREW_MEMBER_COMMANDS: usize = 32;
/// Comments of one review (`crew.reviewComments`), and one comment's text.
pub const MAX_CREW_REVIEW_COMMENTS: usize = 50;
pub const CREW_COMMENT_BYTES: usize = 8 * 1024;
/// `crew4`: a comment's evidence, the command its reviewer ran and what it printed.
pub const CREW_COMMENT_EVIDENCE_BYTES: usize = 2 * 1024;
/// Links or paths that show a report, and its files.
pub const MAX_CREW_EVIDENCE: usize = 10;
pub const MAX_CREW_REPORT_FILES: usize = 50;
/// Times a review goes back to the same reviewer.
pub const MAX_CREW_REVIEW_ROUNDS: u32 = 3;
/// Files `crew.taskDiff` lists, lines of one file's hunks, and characters of one line.
pub const MAX_CREW_DIFF_FILES: usize = 500;
pub const MAX_CREW_DIFF_LINES: usize = 4000;
pub const MAX_CREW_DIFF_LINE_CHARS: usize = 2000;
/// Worktrees `crew.worktrees` gives of one project, in pages.
pub const MAX_CREW_WORKTREES: usize = 500;
/// Spare worktrees a project keeps ready.
pub const MAX_CREW_SPARE_WORKTREES: u32 = 3;
/// Tasks of before the rewrite `crew.oldWorktrees` lists.
pub const MAX_CREW_OLD_WORKTREES: usize = 500;
/// Background jobs `crew.jobs` gives of one project: the running ones and the latest ended.
pub const MAX_CREW_JOBS: usize = 200;
/// As much of a job's last output as a phone is shown.
pub const CREW_JOB_TAIL_BYTES: usize = 4 * 1024;
/// Machines a project's status command may name, and entries of each of their lists.
pub const MAX_CREW_MACHINES: usize = 32;
/// Conditions `crew.watches` gives of one project, and a task's detail of one task.
pub const MAX_CREW_WATCHES: usize = 200;
/// The agents of the computer `crew.agents` lists, and the arguments of one.
pub const MAX_CREW_AGENTS: usize = 64;
pub const MAX_CREW_AGENT_ARGS: usize = 64;
/// Parts of a member card's spec template, and characters of one.
pub const MAX_CREW_TEMPLATE_PARTS: usize = 12;
pub const MAX_CREW_TEMPLATE_CHARS: usize = 40;
/// Handbook sections a member card takes along.
pub const MAX_CREW_HANDBOOK_SECTIONS: usize = 16;
/// Why the person rejects a hand-in, and the note an approval or a review sent back carries.
pub const MAX_CREW_REASON_BYTES: usize = 4 * 1024;

// What the computer's third phone version added to 協作 (`crew3`).

/// Files one "any of these files" condition names.
pub const MAX_CREW_CONDITION_FILES: usize = 8;
/// Disks `crew.machines` gives of this computer, and of each machine a status command reports;
/// and a disk's name.
pub const MAX_CREW_DISKS: usize = 16;
pub const MAX_CREW_DISK_NAME_CHARS: usize = 100;
/// A member's own words on what a command it asks for does.
pub const MAX_CREW_COMMAND_SUMMARY_CHARS: usize = 400;
/// Commands one task has approved for good (`crew.approve` with `always`).
pub const MAX_CREW_ALWAYS_COMMANDS: usize = 32;
/// Goals of a project its leads open none beyond, at most; the computer's default is 12.
pub const MAX_CREW_OPEN_GOALS: u32 = 100;
/// Folders a project's members may read without asking.
pub const MAX_CREW_READ_FOLDERS: usize = 16;
/// Notes a handover page holds, and one note.
pub const MAX_CREW_HANDOVER_NOTES: usize = 5;
pub const CREW_HANDOVER_NOTE_BYTES: usize = 4 * 1024;
/// Metrics one reading of a dashboard keeps.
pub const MAX_CREW_METRICS: usize = 12;
/// What `crew.decisions` looks for.
pub const MAX_CREW_DECISION_QUERY_CHARS: usize = 200;

// The board (`crew4`, `docs/crew-board.md`).
/// A post's text as `crew.thread` and the `crew.board` event carry it: the computer's own limit
/// is [`MAX_CREW_POST_CHARS`] characters.
pub const CREW_POST_BYTES: usize = 8 * 1024;
/// A post's text on a page of `crew.board`, and a pinned decision's.
pub const CREW_POST_PREVIEW_BYTES: usize = 1024;
/// What the person writes in one post or decision.
pub const MAX_CREW_POST_CHARS: usize = 2_000;
/// Paths one post names, each relative to the repository.
pub const MAX_CREW_POST_PATHS: usize = 20;
/// Tasks one post of the person's names.
pub const MAX_CREW_POST_NAMED: usize = 4;
/// Threads on one page of `crew.board`.
pub const MAX_CREW_BOARD_THREADS: usize = 50;
/// Pinned decisions a page of `crew.board` carries, the newest first.
pub const MAX_CREW_BOARD_DECISIONS: usize = 20;
/// Posts of a thread on a page of `crew.board`: the one that opened it and the latest.
pub const CREW_THREAD_PREVIEW_POSTS: usize = 2;
