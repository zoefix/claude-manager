// The board's news (`crew/news/board_text.rs`) and Claude Manager's own board posts
// (`crew/notices/words.rs`) read back, as `crates/cm-crew-news` reads them for the phone.

import { at, ID, type Reader } from './newsReaders';
import type { NewsFiles, NewsPassUp, NewsRole, NewsSaid } from './newsTypes';

/** A writer as the board names it: a member, or the role of one that is none. */
const member = (name: string): { member: string; role?: NewsRole } => {
  const role = roleOf(name);
  return role ? { member: name, role } : { member: name };
};

/** The board's news (`crew/news/board_text.rs`); a line of Claude Manager's stays as it came. */
export const BOARD_READERS: readonly Reader[] = [
  [
    new RegExp(`^(.+?)(?: \\(${ID}\\))? asks you on the board:$`),
    (match) => ({ kind: 'boardQuestion', ...member(at(match, 1)), why: 'named' }),
  ],
  [
    new RegExp(`^(.+?)(?: \\(${ID}\\))? answered your board question:$`),
    (match) => ({ kind: 'boardAnswered', ...member(at(match, 1)) }),
  ],
  [
    new RegExp(`^(.+?)(?: \\(${ID}\\))? posts on the board for you:$`),
    (match) => ({ kind: 'boardPost', ...member(at(match, 1)) }),
  ],
  [
    /^A board warning reached tasks that are done or stopped: (.+?)(?: and (\d+) more)?\. They read it if they go on\.$/,
    (match) => {
      const names = at(match, 1)
        .split(', ')
        .map((named) => named.replace(new RegExp(` \\(${ID}\\)$`), ''))
        .filter(Boolean);
      return { kind: 'boardSettled', names, count: names.length + Number(match[2] ?? 0) };
    },
  ],
  [
    /^The board caused (\d+) turns this hour, its limit: members' posts reach only you until (\S+)\.$/,
    (match) => ({ kind: 'boardBraked', turns: Number(match[1]), until: at(match, 2) }),
  ],
];
export const BOARD_LINE = /^Board: (.*)$/;

/** `a.rs`, `b.rs` and 3 more. */
function filesOf(list: string): NewsFiles | null {
  const more = /^(.*) and (\d+) more$/.exec(list);
  const files = (more ? at(more, 1) : list)
    .split('`, `')
    .map((name) => name.replace(/^`+|`+$/g, ''))
    .filter(Boolean);
  if (files.length === 0) return null;
  return { files, ...(more ? { moreFiles: Number(more[2]) } : {}) };
}

/** How many tasks `“A” (t1) (`a.rs`); “B” (t2) (`b.rs`); and 3 more` names. */
function readersOf(list: string): number {
  const more = /^(.*); and (\d+) more$/.exec(list);
  const shown = (more ? at(more, 1) : list).split('; ').filter(Boolean);
  return shown.length + Number(more?.[2] ?? 0);
}

/** A task as the daemon names it: `“登入頁” (t00001)`. */
const TASK = `“(.*?)” \\(${ID}\\)`;

/** Claude Manager's own board posts (`crew/notices/words.rs`) and their lines for the pilot. */
export const POST_READERS: readonly Reader[] = [
  [
    new RegExp(
      `^${TASK} was merged into the goal's branch (\\S+), changing (.+), which you change too\\. Merge \\S+ into your branch before you report\\.$`,
    ),
    (match) => {
      const files = filesOf(at(match, 3));
      return files
        ? { kind: 'postMerged', title: at(match, 1), branch: at(match, 2), ...files }
        : null;
    },
  ],
  [
    new RegExp(`^The goal's worktree just changed: ${TASK} was merged into it\\.$`),
    (match) => ({ kind: 'postGoalMerged', title: at(match, 1) }),
  ],
  [
    /^Goal “(.*)” landed on (\S+), changing (.+), which you change too\. Merge \S+ into your branch before you report\.$/,
    (match) => {
      const files = filesOf(at(match, 3));
      return files
        ? { kind: 'postLanded', goal: at(match, 1), into: at(match, 2), ...files }
        : null;
    },
  ],
  [
    new RegExp(
      `^${TASK} and ${TASK} both change (.+?) \\(scope of ${ID}: .+; of ${ID}: .+\\)\\. Who does what is the pilot's to decide\\.$`,
    ),
    (match) => {
      const files = filesOf(at(match, 3));
      return files
        ? { kind: 'postOverlap', one: at(match, 1), other: at(match, 2), ...files }
        : null;
    },
  ],
  [
    new RegExp(
      `^${TASK}, which this task waited for, is done: its conclusion, the files it changed and the warnings it posted are in this task's first message\\.$`,
    ),
    (match) => ({ kind: 'postHandoff', title: at(match, 1) }),
  ],
  [
    new RegExp(
      `^Review ${ID} \\((.+?)\\) of ${TASK} reports (ready|fix_then_merge|no verdict), round (\\d+) of 3\\.$`,
    ),
    (match) => ({
      kind: 'reviewVerdict',
      reviewer: at(match, 1),
      title: at(match, 2),
      ...(at(match, 3) === 'no verdict' ? {} : { verdict: at(match, 3) }),
      round: Number(match[4]),
    }),
  ],
  [
    new RegExp(
      `^${TASK} went back to its author with (\\d+) comments? of review ${ID} \\((.+?)\\), round (\\d+) of 3:$`,
    ),
    (match) => ({
      kind: 'reviewSentBack',
      title: at(match, 1),
      comments: Number(match[2]),
      reviewer: at(match, 3),
      round: Number(match[4]),
    }),
  ],
  [
    new RegExp(
      `^${TASK} went back to its author with a note after review ${ID} \\((.+?)\\), round (\\d+) of 3\\.$`,
    ),
    (match) => ({
      kind: 'reviewNote',
      title: at(match, 1),
      reviewer: at(match, 2),
      round: Number(match[3]),
    }),
  ],
  [
    new RegExp(
      `^${TASK} reported its fix; it went back to review ${ID} \\((.+?)\\) for round (\\d+) of 3\\.$`,
    ),
    (match) => ({
      kind: 'reviewFixed',
      title: at(match, 1),
      reviewer: at(match, 2),
      round: Number(match[3]),
    }),
  ],
  [
    new RegExp(
      `^${TASK} reported its fix, but review ${ID} \\((.+?)\\) has had its 3 rounds: the pilot reads the fix\\.$`,
    ),
    (match) => ({ kind: 'reviewRoundsOver', title: at(match, 1), reviewer: at(match, 2) }),
  ],
  [
    new RegExp(
      `^Board: Merging ${TASK} changed files that open tasks change too: (.+)\\. Each was told to take the goal's branch in\\.$`,
    ),
    (match) => ({ kind: 'boardMerged', title: at(match, 1), count: readersOf(at(match, 2)) }),
  ],
  [
    /^Board: Goal “(.*)” landed on (\S+) with files that tasks of this goal change too: (.+)\. Each was told to take \S+ in\.$/,
    (match) => ({
      kind: 'boardLanded',
      goal: at(match, 1),
      into: at(match, 2),
      count: readersOf(at(match, 3)),
    }),
  ],
  [
    new RegExp(
      `^Board: ${TASK} and ${TASK} both change (.+): who does what is yours to decide\\.$`,
    ),
    (match) => {
      const files = filesOf(at(match, 3));
      return files
        ? { kind: 'boardOverlap', one: at(match, 1), other: at(match, 2), ...files }
        : null;
    },
  ],
];
const BOARD_MEANT = new RegExp(
  `^It was for (.+?)(?: \\(${ID}\\))?, which (cannot answer now|did not answer in time|was moved, stopped or closed before it read it)\\.$`,
);
const BOARD_WHY: Record<string, NewsPassUp> = {
  'cannot answer now': 'cannot_answer',
  'did not answer in time': 'unanswered',
  'was moved, stopped or closed before it read it': 'withdrawn',
  'Its thread went past four posts of members.': 'too_long',
  'The board reaches only you for now.': 'lead_only',
  'The person passed it to you.': 'by_you',
};
/** Who a question was meant for when the daemon does not know. */
const OWNER = 'its owner';

/** The role a name of the daemon's stands for, when it is one. */
export function roleOf(name: string): NewsRole | undefined {
  switch (name) {
    case 'the person':
      return 'you';
    case 'the pilot':
      return 'pilot';
    case 'Claude Manager':
      return 'system';
    default:
      return undefined;
  }
}

/** Said of a post read from a member's last words (`CM-POST`). */
const FROM_TEXT = "Read from the member's text, not posted with the tool.";

/** A line of the daemon's own that says more of a board question or post. */
export function readBoardLine(said: NewsSaid, line: string): boolean {
  if (line === FROM_TEXT) {
    if (said.kind !== 'boardQuestion' && said.kind !== 'boardPost') return false;
    said.fromText = true;
    return true;
  }
  if (said.kind === 'boardQuestion') {
    const meant = BOARD_MEANT.exec(line);
    const why = BOARD_WHY[meant ? at(meant, 2) : line];
    if (!why) return false;
    said.why = why;
    if (meant && at(meant, 1) !== OWNER) said.meantFor = at(meant, 1);
    return true;
  }
  if (said.kind === 'boardPost') {
    const left =
      /^(\d+) more owners of its paths were not told: a post reaches six at most\.$/.exec(line);
    if (left) said.left = Number(left[1]);
    return left !== null;
  }
  return false;
}
