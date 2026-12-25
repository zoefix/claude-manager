// The first line of each piece of the daemon's news (`crew/news/text.rs`), read into what it
// says: the rules of `newsLines.json` that `crates/cm-crew-news` reads by too.
import type { NewsDone, NewsKept, NewsRest, NewsSaid, NewsStop } from './newsTypes';

export const ID = 't[a-z0-9]{4,5}';
export const TITLE = `“(.*)” \\(${ID}\\)`;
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

export const exact = (text: string) =>
  new RegExp(`^${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`);

export type Reader = readonly [RegExp, (match: RegExpExecArray) => NewsSaid | null];

export const at = (match: RegExpExecArray, index: number) => match[index] ?? '';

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

export const READERS: readonly Reader[] = [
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
    new RegExp(`^(.+?) stopped on ${TITLE}: plugin “([^”]*)” stopped it\\.$`),
    (match) => ({
      kind: 'stoppedByPlugin',
      plugin: at(match, 3),
      member: at(match, 1),
      title: at(match, 2),
    }),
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
    /^Plugin “([^”]*)” paused all work: nothing starts, merges or lands until it is resumed\.$/,
    (match) => ({ kind: 'pausedByPlugin', plugin: at(match, 1) }),
  ],
  [
    /^Plugin “([^”]*)” resumed all work; what was paused goes on by itself\.$/,
    (match) => ({ kind: 'resumedByPlugin', plugin: at(match, 1) }),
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
    /^What you watch \(.+\) ended: plugin “([^”]*)” cancelled it\.$/,
    (match) => ({ kind: 'watchCancelledByPlugin', plugin: at(match, 1) }),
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
  [
    new RegExp(
      `^${TITLE} had not started, and (.+) is (at|close to) its usage limit, so it went to (.+) by itself\\.$`,
    ),
    (match) => {
      const to = whose(at(match, 4));
      return {
        kind: 'nextAccount',
        title: at(match, 1),
        ...whose(at(match, 2)),
        to: to.worker,
        toMembers: to.members,
        isNearly: match[3] === 'close to',
      };
    },
  ],
];

/** Of a review, what Claude Manager says of it stays as it came. */
export const REVIEW = new RegExp(`^Review of ${TITLE}: (.*)$`);
