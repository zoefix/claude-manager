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
  | 'sentTo'
  | 'notSent'
  | 'step'
  | 'files'
  | 'reason'
  | 'answer'
  | 'summary'
  | 'disks'
  | 'scriptNew'
  | 'scriptSame'
  | 'scriptChanged'
  | 'scriptLines'
  | 'changes'
  | 'rule';

/** Words that came with a piece of news: a member's, a program's, the person's. */
export interface NewsPart {
  /** What they are; none where they are only as they came. */
  label: NewsLabel | null;
  text: string;
}

export type NewsDone = 'done' | 'unverified' | 'waiting_external' | 'needs_decision' | 'failed';
/** Why a rejected hand-in did not go back to its member. */
export type NewsKept = 'rounds' | 'gone' | 'unavailable' | 'failed';
export type NewsStop =
  | 'quiet'
  | 'exited'
  | 'error'
  | 'refused'
  | 'cannot_start'
  | 'by_you'
  | 'update'
  | 'other';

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
  | { kind: 'question' | 'approval' | 'approvalSame'; member: string; title: string }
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
  | ({ kind: 'restingUnknown' | 'unavailable' | 'memberBack' } & NewsRest)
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
  | { kind: 'watchAgain' | 'watchEnded'; count: number }
  | { kind: 'jobExited'; code: number }
  | { kind: 'handInMerged'; title: string; commit?: string }
  | { kind: 'handInRejected' | 'handInWithdrawn' | 'handInWaits' | 'review'; title: string }
  | { kind: 'handInReturned'; title: string; member: string; round: number; of: number }
  | {
      kind: 'handInKept';
      title: string;
      member: string;
      why: NewsKept;
      /** How often it went back already, when that is why. */
      times?: number;
    }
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
  /** A merge of the pilot's: `merged` of the `count` tasks told went in; the others came in its
   * answer first when `isRest`, else its answer was lost. */
  | { kind: 'merges'; merged: number; count: number; isRest: boolean }
  /** The person decided on a rule of 駕駛員's; the rule, as its tool writes it, comes first. */
  | { kind: 'ruleDecided'; rule: string; decision: RuleDecision };

export type RuleDecision = 'confirmed' | 'declined' | 'revoked';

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
const RULE_ID = 'r[0-9a-f]+';

const DONE: Record<string, NewsDone> = {
  'reports done': 'done',
  'reports done, not verified yet': 'unverified',
  'reports that it waits for something outside it': 'waiting_external',
  'reports that something must be decided first': 'needs_decision',
  'reports that it could not do': 'failed',
};

const KEPT: Record<string, NewsKept> = {
  'its card is not in the project any more': 'gone',
  'its account cannot work now': 'unavailable',
  'the message could not reach it': 'failed',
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
  'Its script, not approved before in this goal:': 'scriptNew',
  'Its script, the same as when it was approved in this goal:': 'scriptSame',
  'Its script, changed since it was approved in this goal:': 'scriptChanged',
  'Its first lines:': 'scriptLines',
  'What changed since then:': 'changes',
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

const merges = (match: RegExpExecArray, isRest: boolean): NewsSaid => ({
  kind: 'merges',
  merged: Number(match[1]),
  count: Number(match[2]),
  isRest,
});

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
    new RegExp(`^(.+?) asks to run the same command for ${TITLE}\\.$`),
    (match) => ({ kind: 'approvalSame', member: at(match, 1), title: at(match, 2) }),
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
    /^(.+) can work again\.$/,
    (match) => ({ kind: 'memberBack', ...resting(at(match, 1)), count: 0 }),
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
    /^What you watch \(.+\) happened, (\d+) times? so far; it goes on\.$/,
    (match) => ({ kind: 'watchAgain', count: Number(at(match, 1)) }),
  ],
  [
    /^What you watch \(.+\) ended as its time ran out; it happened (\d+) times?\.$/,
    (match) => ({ kind: 'watchEnded', count: Number(at(match, 1)) }),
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
    new RegExp(
      `^The project's queue rejected ${TITLE}, so it went back to (.+) by itself \\((\\d+) of (\\d+)\\)\\.$`,
    ),
    (match) => ({
      kind: 'handInReturned',
      title: at(match, 1),
      member: at(match, 2),
      round: Number(match[3]),
      of: Number(match[4]),
    }),
  ],
  [
    new RegExp(
      `^The project's queue rejected ${TITLE}, and it did not go back to (.+?): (it already went back (\\d+) times|.+)\\.$`,
    ),
    (match) => {
      const base = { kind: 'handInKept', title: at(match, 1), member: at(match, 2) } as const;
      if (match[4] !== undefined) return { ...base, why: 'rounds', times: Number(match[4]) };
      const why = KEPT[at(match, 3)];
      return why ? { ...base, why } : null;
    },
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
  [
    /^Your merge went on after it answered and is done now; merged: (\d+) of the (\d+) tasks it was still merging\.$/,
    (match) => merges(match, true),
  ],
  [
    /^Your merge is done, but its answer did not reach you; merged: (\d+) of its (\d+) tasks\.$/,
    (match) => merges(match, false),
  ],
  [
    new RegExp(
      `^The person confirmed your rule (${RULE_ID}); members of this goal now run what it covers without asking:$`,
    ),
    (match) => ({ kind: 'ruleDecided', rule: at(match, 1), decision: 'confirmed' }),
  ],
  [
    new RegExp(`^The person declined your rule (${RULE_ID}):$`),
    (match) => ({ kind: 'ruleDecided', rule: at(match, 1), decision: 'declined' }),
  ],
  [
    new RegExp(
      `^The person revoked your rule (${RULE_ID}); what it covered is asked about again:$`,
    ),
    (match) => ({ kind: 'ruleDecided', rule: at(match, 1), decision: 'revoked' }),
  ],
];

/** Of a review, what Claude Manager says of it stays as it came. */
const REVIEW = new RegExp(`^Review of ${TITLE}: (.*)$`);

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
    case 'handInReturned':
    case 'handInKept':
      return 'reason';
    case 'outsideScope':
      return 'files';
    case 'disksLow':
      return 'disks';
    case 'ruleDecided':
      return 'rule';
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
  if (said.kind === 'memberBack') {
    const tasks = /^Its tasks here go on by themselves: (.+)\.$/.exec(line);
    if (tasks) said.count = namedCount(at(tasks, 1));
    return tasks !== null;
  }
  if (said.kind === 'quota') {
    if (line === 'New tasks on it wait for the reset.') said.isHeld = true;
    return (
      line === 'New tasks on it wait for the reset.' || line === 'New tasks still start on it.'
    );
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

/** What a watch did with 駕駛員's words: the task's title, or why they were not sent. */
function sentPart(said: NewsSaid, line: string): NewsPart | null {
  if (said.kind !== 'watchMet' && said.kind !== 'watchAgain') return null;
  const to = new RegExp(`^Your message went to ${TITLE}\\.$`).exec(line);
  if (to) return { label: 'sentTo', text: at(to, 1) };
  const not = new RegExp(`^Your message to ${ID} was not sent: (.+)\\.$`).exec(line);
  return not ? { label: 'notSent', text: at(not, 1) } : null;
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
    for (const [pattern, read] of READERS) {
      const match = pattern.exec(head.text);
      said = match ? read(match) : null;
      if (said) break;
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
    } else {
      const sent = sentPart(said, piece.text);
      if (sent) parts.push(sent);
      else if (!readLine(said, piece.text)) parts.push({ label: null, text: piece.text });
    }
  }
  if (answer.length > 0) parts.push({ label: 'answer', text: answer.join('\n') });
  return { said, parts, original };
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
