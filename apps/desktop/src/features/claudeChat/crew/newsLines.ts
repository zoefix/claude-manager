// The news the daemon types in for 駕駛員 (`crew/news/text.rs`), read back into what each piece says,
// so that the person reads it in their language while Claude reads the English. `newsLines.json`
// (beside `crates/cm-crew-news`, which reads the same news for the phone's core) has each kind as
// the daemon says it, which the tests of every end hold to; a piece that reads otherwise is left
// as it came.

export type NewsLabel =
  | 'question'
  | 'options'
  | 'command'
  | 'why'
  | 'conclusion'
  | 'forLead'
  | 'forBoss'
  | 'report'
  | 'detail'
  | 'lastLines'
  | 'watched'
  | 'seen'
  | 'note'
  | 'step'
  | 'files'
  | 'reason'
  | 'answer'
  | 'summary'
  | 'disks'
  | 'paths'
  | 'post';

/** Words that came with a piece of news: a member's, a program's, the person's. */
export interface NewsPart {
  /** What they are; none where they are only as they came. */
  label: NewsLabel | null;
  text: string;
}

export type NewsDone = 'done' | 'unverified' | 'waiting_external' | 'needs_decision' | 'failed';
export type NewsStop =
  | 'quiet'
  | 'exited'
  | 'error'
  | 'refused'
  | 'cannot_start'
  | 'by_you'
  | 'update'
  | 'other';

/** Why a board question is the pilot's (`docs/crew-board.md`). */
export type NewsPassUp =
  | 'named'
  | 'cannot_answer'
  | 'unanswered'
  | 'withdrawn'
  | 'too_long'
  | 'lead_only'
  | 'by_you';

/** Who is at a limit: an account and its members, or one model family of it. */
export interface NewsRest {
  worker: string;
  members: string[];
  /** The model family whose limit it is, when only its tasks rest. */
  family?: string;
  /** The account's cards on other model families, which keep working. */
  others?: string[];
  count: number;
}

export type NewsSaid =
  | { kind: 'question' | 'approval'; member: string; title: string }
  | {
      kind: 'done';
      how: NewsDone;
      member: string;
      title: string;
      variant?: number;
      of?: number;
      verdict?: string;
      comments?: number;
    }
  | { kind: 'stopped'; reason: NewsStop; member: string; title: string }
  | { kind: 'stuckGone'; title: string; member: string }
  | { kind: 'stuckDiscarded'; title: string; count: number }
  | ({ kind: 'resting'; until: string } & NewsRest)
  | ({ kind: 'restingUnknown' | 'unavailable' } & NewsRest)
  | { kind: 'lineupApplied'; cards: string }
  | {
      kind:
        | 'lineupDismissed'
        | 'paused'
        | 'resumed'
        | 'jobStopped'
        | 'jobUnknown'
        | 'watchMet'
        | 'watchCancelled'
        | 'watchMissed'
        | 'userAnswered'
        | 'userDismissed'
        | 'disksLow';
    }
  | { kind: 'movedIn'; title: string; count: number }
  | { kind: 'jobExited'; code: number }
  | { kind: 'handInMerged'; title: string; commit?: string }
  | { kind: 'handInRejected' | 'handInWithdrawn' | 'handInWaits' | 'review'; title: string }
  | { kind: 'silent'; member: string; title: string; minutes: number }
  | {
      kind: 'quota';
      worker: string;
      members: string[];
      percent: number;
      window: 'five_hour' | 'weekly';
      resets?: string;
      isHeld: boolean;
    }
  | {
      kind: 'quotaRunsOut';
      worker: string;
      members: string[];
      window: 'five_hour' | 'weekly';
      /** The model family a window of its own is of. */
      windowName?: string;
      runsOutAt: string;
      resets?: string;
      /** The goal's cards that could take more now, once its line is read. */
      room?: string[];
    }
  | { kind: 'variantsMerged' | 'variantsSettled'; title: string; count: number }
  | { kind: 'outsideScope'; member: string; title: string }
  | { kind: 'chatsBusy'; count: number }
  | { kind: 'boardQuestion'; member: string; why: NewsPassUp; meantFor?: string }
  | { kind: 'boardPost'; member: string; left?: number }
  | { kind: 'boardAnswered'; member: string }
  | { kind: 'boardSettled'; names: string[]; count: number }
  | { kind: 'boardBraked'; turns: number; until: string }
  | { kind: 'boardLine' }
  | { kind: 'boardMerged'; title: string; count: number }
  | { kind: 'boardLanded'; goal: string; into: string; count: number }
  | ({ kind: 'boardOverlap' | 'postOverlap'; one: string; other: string } & NewsFiles)
  | ({ kind: 'postMerged'; title: string; branch: string } & NewsFiles)
  | { kind: 'postGoalMerged' | 'postHandoff'; title: string }
  | ({ kind: 'postLanded'; goal: string; into: string } & NewsFiles)
  | { kind: 'reviewVerdict'; reviewer: string; title: string; verdict?: string; round: number }
  | { kind: 'reviewSentBack'; title: string; comments: number; reviewer: string; round: number }
  | { kind: 'reviewNote' | 'reviewFixed'; title: string; reviewer: string; round: number }
  | { kind: 'reviewRoundsOver'; title: string; reviewer: string };

/** Files a board post names: the first ones, and how many more. */
export interface NewsFiles {
  files: string[];
  moreFiles?: number;
}

export interface NewsEntry {
  /** What it says; null where the daemon's words are not known here. */
  said: NewsSaid | null;
  parts: NewsPart[];
  /** As it came, for one not known here. */
  original: string;
}

export interface NewsLines {
  entries: NewsEntry[];
  /** How many more come in a later message. */
  more: number;
}

const HEAD = /^\s*\[Crew update\]\n/;
const ABOUT = "News of this goal's tasks.";
const MORE = /^(\d+) more come after this\.$/;
const DATA_OPEN = /^<data ([\da-f]+)>$/;
const NEXT = 'Next: ';

const ID = 't[a-z0-9]{4,5}';
const TITLE = `“(.*)” \\(${ID}\\)`;
/** A task's own id, which only tools name it by. */
const TASK_ID = new RegExp(` \\(${ID}\\)`, 'g');

const DONE: Record<string, NewsDone> = {
  'reports done': 'done',
  'reports done, not verified yet': 'unverified',
  'reports that it waits for something outside it': 'waiting_external',
  'reports that something must be decided first': 'needs_decision',
  'reports that it could not do': 'failed',
};

const STOPS: Record<string, NewsStop> = {
  'its turns ended without a report or a question': 'quiet',
  'its program ended by itself': 'exited',
  'the same error three times in a row': 'error',
  'the provider refuses this conversation, and would again for this member': 'refused',
  'it could not start, three times': 'cannot_start',
  'the person stopped it': 'by_you',
  'Claude Manager was updated': 'update',
  'it was stopped': 'other',
};

/** What a line before a member's words says they are. */
const LABELS: Record<string, NewsLabel> = {
  'Options:': 'options',
  'Why:': 'why',
  'Its last lines:': 'lastLines',
  'Watched:': 'watched',
  'Seen:': 'seen',
  'Your note:': 'note',
  'Its last step:': 'step',
  "Their answer, the person's own words:": 'answer',
  'Its summary, as the person reads it first:': 'summary',
  'Paths:': 'paths',
};

/** Where a done task's report says what, inside its members' words. */
const SAID: readonly (readonly [string, NewsLabel])[] = [
  ['Conclusion: ', 'conclusion'],
  ['For you: ', 'forLead'],
  ['For the person: ', 'forBoss'],
  ['Report: ', 'report'],
];

const exact = (text: string) => new RegExp(`^${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`);

type Reader = readonly [RegExp, (match: RegExpExecArray) => NewsSaid | null];

const at = (match: RegExpExecArray, index: number) => match[index] ?? '';

/** An account and the members on it: `Work (前端, 後端)`. */
function whose(named: string): { worker: string; members: string[] } {
  const found = /^(.+) \(([^()]*)\)$/.exec(named);
  if (!found) return { worker: named, members: [] };
  return { worker: at(found, 1), members: at(found, 2).split(', ').filter(Boolean) };
}

/**
 * Who is at a limit: `Work (前端, 後端)`, or a model family of it, with its cards that go on:
 * `Work on its Claude/GPT models (前端; its cards on other models keep working: 審查)`.
 */
function resting(named: string): Omit<NewsRest, 'count'> {
  const found = /^(.+) on its (.+) models \(([^()]*)\)$/.exec(named);
  if (!found) return whose(named);
  const [own = '', others] = at(found, 3).split('; its cards on other models keep working: ');
  return {
    worker: at(found, 1),
    members: own.split(', ').filter(Boolean),
    family: at(found, 2),
    ...(others === undefined ? {} : { others: others.split(', ').filter(Boolean) }),
  };
}

/** How many tasks a list of ids names: `t00001, t00002 and 3 more`. */
export function namedCount(list: string): number {
  const more = / and (\d+) more$/.exec(list);
  const ids = (more ? list.slice(0, more.index) : list).split(', ').filter(Boolean);
  return ids.length + Number(more?.[1] ?? 0);
}

const READERS: readonly Reader[] = [
  [
    new RegExp(`^(.+?) asks to run a command for ${TITLE}\\. Read it whole:$`),
    (match) => ({ kind: 'approval', member: at(match, 1), title: at(match, 2) }),
  ],
  [
    new RegExp(`^(.+?) asks about ${TITLE}:$`),
    (match) => ({ kind: 'question', member: at(match, 1), title: at(match, 2) }),
  ],
  [
    new RegExp(
      `^(.+?) (${Object.keys(DONE).join('|')}): ${TITLE}(?: \\(variant (\\d+) of (\\d+)\\))?\\.$`,
    ),
    (match) => {
      const how = DONE[at(match, 2)];
      if (!how) return null;
      const variant = match[4] ? { variant: Number(match[4]), of: Number(match[5]) } : {};
      return { kind: 'done', how, member: at(match, 1), title: at(match, 3), ...variant };
    },
  ],
  [
    new RegExp(`^(.+?) stopped on ${TITLE}: (.+)\\.$`),
    (match) => {
      const reason = STOPS[at(match, 3)];
      return reason ? { kind: 'stopped', reason, member: at(match, 1), title: at(match, 2) } : null;
    },
  ],
  [
    new RegExp(`^${TITLE} waits, and (.+), who was to do it, is not in the project any more\\.$`),
    (match) => ({ kind: 'stuckGone', title: at(match, 1), member: at(match, 2) }),
  ],
  [
    new RegExp(`^${TITLE} waits for work that was discarded: (.+)\\.$`),
    (match) => ({ kind: 'stuckDiscarded', title: at(match, 1), count: namedCount(at(match, 2)) }),
  ],
  [
    /^(.+) is at its usage limit until (\S+)\.$/,
    (match) => ({ kind: 'resting', ...resting(at(match, 1)), until: at(match, 2), count: 0 }),
  ],
  [
    /^(.+) is at its usage limit; when it resets is not known\.$/,
    (match) => ({ kind: 'restingUnknown', ...resting(at(match, 1)), count: 0 }),
  ],
  [
    /^(.+) cannot work now; the person was told\.$/,
    (match) => ({ kind: 'unavailable', ...resting(at(match, 1)), count: 0 }),
  ],
  [
    /^The person applied your lineup\. The cards it set: (.*)\. Call members for the project's members now\.$/,
    (match) => ({ kind: 'lineupApplied', cards: at(match, 1) }),
  ],
  [
    exact('The person dismissed your lineup. Go on with the members there are.'),
    () => ({ kind: 'lineupDismissed' }),
  ],
  [
    exact('The person paused all work: nothing starts, merges or lands until it is resumed.'),
    () => ({ kind: 'paused' }),
  ],
  [
    exact('The person resumed all work; what was paused goes on by itself.'),
    () => ({ kind: 'resumed' }),
  ],
  [
    // The pilot was called the lead, as news from before the rename says.
    /^The (?:pilot|lead) of goal “(.*)” \(\S+\) moved these tasks to this goal: (.+)\. They are this goal's now\.$/,
    (match) => ({ kind: 'movedIn', title: at(match, 1), count: namedCount(at(match, 2)) }),
  ],
  [
    new RegExp(
      `^Job \\S+(?: of task ${ID})? (was stopped|ended with exit code (-?\\d+)|ended, and how is not known):$`,
    ),
    (match) => {
      if (match[2] !== undefined) return { kind: 'jobExited', code: Number(match[2]) };
      return { kind: at(match, 1) === 'was stopped' ? 'jobStopped' : 'jobUnknown' };
    },
  ],
  [
    /^What you watch \(.+\) (happened|ended: the person cancelled it|did not happen in time)\.$/,
    (match) => {
      const how = at(match, 1);
      if (how === 'happened') return { kind: 'watchMet' };
      return { kind: how.startsWith('ended') ? 'watchCancelled' : 'watchMissed' };
    },
  ],
  [
    new RegExp(`^The project's queue merged ${TITLE}(?: as (.+))?\\.$`),
    (match) => ({
      kind: 'handInMerged',
      title: at(match, 1),
      ...(match[2] ? { commit: match[2] } : {}),
    }),
  ],
  [
    new RegExp(`^The project's queue rejected ${TITLE}\\.$`),
    (match) => ({ kind: 'handInRejected', title: at(match, 1) }),
  ],
  [
    new RegExp(`^The person withdrew ${TITLE} from the project's queue\\.$`),
    (match) => ({ kind: 'handInWithdrawn', title: at(match, 1) }),
  ],
  [
    new RegExp(
      `^The project's queue says it merged ${TITLE}, but it cannot be taken in here yet\\.$`,
    ),
    (match) => ({ kind: 'handInWaits', title: at(match, 1) }),
  ],
  [
    new RegExp(`^(.+?) has put nothing out for (\\d+) minutes on ${TITLE}\\.$`),
    (match) => ({
      kind: 'silent',
      member: at(match, 1),
      title: at(match, 3),
      minutes: Number(match[2]),
    }),
  ],
  [
    /^(.+) has used (\d+)% of its (week|5-hour) limit(?:, resets (\S+))?\.$/,
    (match) => ({
      kind: 'quota',
      ...whose(at(match, 1)),
      percent: Number(match[2]),
      window: match[3] === 'week' ? 'weekly' : 'five_hour',
      ...(match[4] ? { resets: match[4] } : {}),
      isHeld: false,
    }),
  ],
  [
    /^(.+) runs out of its (.+) usage at about (\S+) at this rate(?:, before it resets (\S+))?\.$/,
    (match) => {
      const window = /^(?:(.+) )?(5-hour|weekly)$/.exec(at(match, 2));
      if (!window) return null;
      return {
        kind: 'quotaRunsOut',
        ...whose(at(match, 1)),
        window: window[2] === 'weekly' ? 'weekly' : 'five_hour',
        ...(window[1] ? { windowName: window[1] } : {}),
        runsOutAt: at(match, 3),
        ...(match[4] ? { resets: match[4] } : {}),
      };
    },
  ],
  [
    /^One variant of “(.*)” is merged; still open: (.+)\.$/,
    (match) => ({ kind: 'variantsMerged', title: at(match, 1), count: namedCount(at(match, 2)) }),
  ],
  [
    /^Every variant of “(.*)” is settled: (.+)\.$/,
    (match) => ({ kind: 'variantsSettled', title: at(match, 1), count: namedCount(at(match, 2)) }),
  ],
  [
    new RegExp(`^(.+?)'s changes to ${TITLE} go beyond its scope:$`),
    (match) => ({ kind: 'outsideScope', member: at(match, 1), title: at(match, 2) }),
  ],
  [
    /^Every conversation Claude Manager keeps for crews is in use, so these wait: (.+)\.$/,
    (match) => ({ kind: 'chatsBusy', count: namedCount(at(match, 1)) }),
  ],
  [exact('The person answered your question:'), () => ({ kind: 'userAnswered' })],
  [
    exact('The person dismissed your question, so do as you think best:'),
    () => ({ kind: 'userDismissed' }),
  ],
  [
    exact('Nearly full, under 20 GB and a tenth free; nothing waits for it:'),
    () => ({ kind: 'disksLow' }),
  ],
];

/** Of a review, what Claude Manager says of it stays as it came. */
const REVIEW = new RegExp(`^Review of ${TITLE}: (.*)$`);

/** The board's news (`crew/news/board_text.rs`); a line of Claude Manager's stays as it came. */
const BOARD_READERS: readonly Reader[] = [
  [
    new RegExp(`^(.+?)(?: \\(${ID}\\))? asks you on the board:$`),
    (match) => ({ kind: 'boardQuestion', member: at(match, 1), why: 'named' }),
  ],
  [
    new RegExp(`^(.+?)(?: \\(${ID}\\))? answered your board question:$`),
    (match) => ({ kind: 'boardAnswered', member: at(match, 1) }),
  ],
  [
    new RegExp(`^(.+?)(?: \\(${ID}\\))? posts on the board for you:$`),
    (match) => ({ kind: 'boardPost', member: at(match, 1) }),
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
const BOARD_LINE = /^Board: (.*)$/;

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
const POST_READERS: readonly Reader[] = [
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

/** The words that come first without a line saying what they are. */
function firstLabel(said: NewsSaid): NewsLabel | null {
  switch (said.kind) {
    case 'question':
    case 'userAnswered':
    case 'userDismissed':
      return 'question';
    case 'approval':
    case 'jobExited':
    case 'jobStopped':
    case 'jobUnknown':
      return 'command';
    case 'stopped':
      return 'detail';
    case 'resting':
    case 'restingUnknown':
    case 'unavailable':
    case 'handInWaits':
      return 'why';
    case 'handInRejected':
      return 'reason';
    case 'outsideScope':
      return 'files';
    case 'disksLow':
      return 'disks';
    case 'boardQuestion':
      return 'question';
    case 'boardPost':
    case 'boardAnswered':
      return 'post';
    default:
      return null;
  }
}

type Piece = { isData: boolean; text: string };

/** A line of the daemon's own that says something of the news it follows. */
function readLine(said: NewsSaid, line: string): boolean {
  if (said.kind === 'done') {
    const verdict = /^Verdict: (\S+), comments: (\d+)\.$/.exec(line);
    if (verdict) {
      said.verdict = verdict[1];
      said.comments = Number(verdict[2]);
      return true;
    }
    return new RegExp(`^read ${ID} for the whole report\\.$`).test(line);
  }
  if (said.kind === 'resting' || said.kind === 'restingUnknown' || said.kind === 'unavailable') {
    const tasks = /^Its tasks here wait and go on by themselves: (.+)\.$/.exec(line);
    if (tasks) said.count = namedCount(at(tasks, 1));
    return tasks !== null;
  }
  if (said.kind === 'quota') {
    if (line === 'New tasks on it wait for the reset.') said.isHeld = true;
    return (
      line === 'New tasks on it wait for the reset.' || line === 'New tasks still start on it.'
    );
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
  if (said.kind === 'quotaRunsOut') {
    const room = /^Cards with room now: (.+)\.$/.exec(line);
    if (room) said.room = at(room, 1).split(', ');
    else if (line === 'No card has room now.') said.room = [];
    else return false;
    return true;
  }
  return false;
}

/** A done task's report as its parts: its conclusion, what it says for whom. */
function reportParts(text: string): NewsPart[] {
  const parts: NewsPart[] = [];
  for (const line of text.split('\n')) {
    const found = SAID.find(([prefix]) => line.startsWith(prefix));
    const last = parts.at(-1);
    if (found) parts.push({ label: found[1], text: line.slice(found[0].length) });
    else if (last) last.text = `${last.text}\n${line}`;
    else parts.push({ label: null, text: line });
  }
  return parts;
}

function entryOf(pieces: readonly Piece[]): NewsEntry {
  const original = pieces
    .filter((piece) => piece.isData || !piece.text.startsWith(NEXT))
    .map((piece) => (piece.isData ? piece.text : piece.text.replace(TASK_ID, '')))
    .join('\n');
  const [head, ...rest] = pieces;
  const unknown: NewsEntry = { said: null, parts: [], original };
  if (!head || head.isData) return unknown;
  const parts: NewsPart[] = [];
  let said: NewsSaid | null = null;
  const review = REVIEW.exec(head.text);
  if (review) {
    said = { kind: 'review', title: at(review, 1) };
    if (at(review, 2)) parts.push({ label: null, text: at(review, 2) });
  } else {
    for (const [pattern, read] of [...READERS, ...POST_READERS, ...BOARD_READERS]) {
      const match = pattern.exec(head.text);
      said = match ? read(match) : null;
      if (said) break;
    }
    const line = said ? null : BOARD_LINE.exec(head.text);
    if (line) {
      said = { kind: 'boardLine' };
      if (at(line, 1)) parts.push({ label: null, text: at(line, 1) });
    }
  }
  if (!said) return unknown;
  let label: NewsLabel | null = firstLabel(said);
  const answer: string[] = [];
  let isAnswer = false;
  for (const piece of rest) {
    if (piece.isData) {
      if (!piece.text) continue;
      if (said.kind === 'done' && label === null) parts.push(...reportParts(piece.text));
      else parts.push({ label, text: piece.text });
      label = null;
    } else if (piece.text.startsWith(NEXT)) {
      break;
    } else if (LABELS[piece.text]) {
      label = LABELS[piece.text] ?? null;
      isAnswer = label === 'answer';
    } else if (isAnswer && /^>( |$)/.test(piece.text)) {
      answer.push(piece.text.replace(/^> ?/, ''));
    } else if (!readLine(said, piece.text)) {
      parts.push({ label: null, text: piece.text });
    }
  }
  if (answer.length > 0) parts.push({ label: 'answer', text: answer.join('\n') });
  return { said, parts, original };
}

/** One of Claude Manager's own board posts (`system`) as what it says; what is not known here
 * stays as it came. */
export function postLines(text: string): NewsEntry {
  const pieces = text
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => ({ isData: false, text: line }));
  return entryOf(pieces);
}

/** A `[Crew update]` message as its pieces of news; null for any other text. */
export function newsLines(text: string): NewsLines | null {
  const normal = text.replace(/\r\n?/g, '\n');
  if (!HEAD.test(normal)) return null;
  const entries: NewsEntry[] = [];
  let more = 0;
  let pieces: Piece[] = [];
  let data: { end: string; lines: string[] } | null = null;
  const close = () => {
    if (pieces.length > 0) entries.push(entryOf(pieces));
    pieces = [];
  };
  for (const line of normal.replace(HEAD, '').split('\n')) {
    if (data) {
      if (line === data.end) {
        pieces.push({ isData: true, text: data.lines.join('\n').trim() });
        data = null;
      } else data.lines.push(line);
      continue;
    }
    const opened = DATA_OPEN.exec(line);
    const count = MORE.exec(line);
    if (opened) data = { end: `</data ${opened[1]}>`, lines: [] };
    else if (line.trim() === '') close();
    else if (count) more = Number(count[1]);
    else if (!(entries.length === 0 && pieces.length === 0 && line.startsWith(ABOUT))) {
      pieces.push({ isData: false, text: line });
    }
  }
  if (data) pieces.push({ isData: true, text: data.lines.join('\n').trim() });
  close();
  return { entries, more };
}
