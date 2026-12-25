import type { TFunction } from 'i18next';
import { saidName } from '@/features/claudeChat/provider';
import { toolVerb } from '@/features/claudeChat/toolSummary';
import type { CrewInboxKind, CrewProblem, DiskMoveFailure, Provider } from '@/gen/proto';
import type { DeskNotice, DeskNoticeBody, DeskNoticeReminder } from '@/ipc/types';
import { formatBytes, formatClockTime, formatList, formatNumber, joinedCjk } from '@/lib/format';
import { tildePath } from '@/lib/paths';
import { plainLine, plainParagraphs } from '@/lib/plainText';
import type { Speech } from './words';

// What a card says. Only names and sentences of the app's own frame it: what Claude, a member or
// a plugin wrote is plain text inside, cleaned once more here, and never makes a title that says
// who is asking.

/** Enough for a plugin's title, which the daemon cuts long before. */
const MOST_TITLE = 400;
/** As much as the daemon lets through: nothing that is answered here may be cut here. */
export const MOST_TEXT = 2000;

export interface Said {
  title: string;
  /** Under the title, a paragraph each. */
  lines: readonly string[];
}

type QuotaWindow = 'fiveHour' | 'weekly' | 'other';

export function windowOf(name: string): QuotaWindow {
  if (name === 'five_hour') return 'fiveHour';
  return name === 'weekly' || name.startsWith('seven_day') ? 'weekly' : 'other';
}

/** What became of a limit; it says whose it is where the daemon does. */
function limitTitle(
  news: 'reached' | 'restored' | 'nearlyFull',
  { provider, window }: { provider?: Provider; window: string },
  t: TFunction,
): string {
  const span = windowOf(window);
  const name = saidName(provider);
  if (!name) return t(`notices.title.quota.${news}.${span}`);
  // What a company allows is no window of the person's own.
  if (window === 'workspace' && news !== 'nearlyFull') {
    return t(`notices.title.quota.workspace.${news}`, { name });
  }
  return t(`notices.title.quota.named.${news}.${span}`, { name });
}

/** What keeps somebody from working; it says whose agent that is where the daemon does. */
function downTitle(
  { provider, problem }: { provider?: Provider; problem?: CrewProblem },
  t: TFunction,
): string {
  const why = PROBLEMS.find((each) => each === problem) ?? 'plain';
  const name = saidName(provider);
  return name ? t(`notices.title.down.named.${why}`, { name }) : t(`notices.title.down.${why}`);
}

const WAITS = [
  'lineup',
  'folder',
  'sign_in',
  'authorize',
  'org_settings',
  'lead_menu',
  'chat_card',
  'new_goal',
  'rule',
] as const satisfies readonly CrewInboxKind[];

const PROBLEMS = [
  'signed_out',
  'program_missing',
  'version_not_allowed',
  'needs_authorization',
  'cannot_start',
  'org_settings',
] as const satisfies readonly CrewProblem[];

/** Why a sandbox stayed where it was. */
const STAYS = [
  'mismatch',
  'targetLost',
  'targetFull',
  'copy',
] as const satisfies readonly DiskMoveFailure[];

/** Which of the app's own titles a request to run something has. */
function toolTitle(tool: string | undefined, { t }: Speech): string {
  switch (tool === undefined ? 'run' : toolVerb(tool)) {
    case 'run':
      return t('notices.title.command');
    case 'edit':
    case 'write':
      return t('notices.title.write');
    case 'read':
    case 'grep':
    case 'glob':
      return t('notices.title.read');
    case 'fetch':
      return t('notices.title.page');
    case 'search':
      return t('notices.title.search');
    default:
      return t('notices.title.tool', { tool: plainLine(tool ?? '', 60) });
  }
}

function written(text: string | undefined): string[] {
  const clean = plainParagraphs(text ?? '', MOST_TEXT);
  return clean === '' ? [] : [clean];
}

/** 「已用 92%，18:30 恢復」 */
const joined = (parts: readonly string[], { t }: Speech) => parts.join(t('notices.say.join'));

function adviceLine(advice: { approve: boolean; note?: string }, { t }: Speech): string {
  const said = advice.approve ? t('notices.say.advice.yes') : t('notices.say.advice.no');
  const note = plainParagraphs(advice.note ?? '', MOST_TEXT);
  return note === '' ? said : t('notices.say.advice.with', { advice: said, note });
}

/** Where an account's sandbox went, and what became of the files where it was. */
function movedLines(
  body: Extract<DeskNoticeBody, { kind: 'diskMoved' }>,
  { t, locale }: Speech,
): string[] {
  const path = tildePath(plainLine(body.to, MOST_TEXT));
  const lines = [
    body.isDefault
      ? t('notices.say.disk.atDefault')
      : joinedCjk(t('notices.say.disk.at', { path })),
  ];
  if (body.isUnchecked) lines.push(t('notices.say.disk.unchecked'));
  else if (body.freed > 0) {
    lines.push(t('notices.say.disk.freed', { size: formatBytes(body.freed, locale) }));
  }
  return lines;
}

/** A card's words, but for a question's, which has pages of its own. */
export function sayOf(notice: DeskNotice, speech: Speech): Said {
  const { body } = notice;
  const { t, locale, now } = speech;
  const clock = (at: string) => formatClockTime(at, now, locale);
  switch (body.kind) {
    case 'question':
      return { title: plainParagraphs(body.questions[0]?.text ?? '', MOST_TEXT), lines: [] };
    case 'approval': {
      const lines = written(body.why);
      if (body.advice) lines.push(adviceLine(body.advice, speech));
      return { title: toolTitle(body.tool, speech), lines };
    }
    case 'plan': {
      const { then } = body;
      const isKnown = then === 'default' || then === 'acceptEdits' || then === 'auto';
      const lines = isKnown ? [t(`notices.say.then.${then}`)] : [];
      return { title: t('notices.title.plan'), lines };
    }
    case 'subSession': {
      const lines = written(body.title);
      const agent = saidName(body.provider);
      if (agent) lines.push(t('notices.say.withAgent', { agent }));
      if (body.isWorktree) lines.push(t('notices.say.worktree'));
      return { title: t('notices.title.subSession'), lines };
    }
    case 'terminal':
      return { title: t('notices.title.terminal'), lines: written(body.menu) };
    case 'report':
      return { title: t('notices.title.report'), lines: written(body.text) };
    case 'merge': {
      // As the app's own card asks it, and never short of the branch's name.
      const into = plainLine(body.into ?? '', MOST_TEXT);
      const title = into === '' ? t('notices.title.merge') : t('notices.title.mergeInto', { into });
      return { title, lines: [] };
    }
    case 'handIn':
      return { title: t('notices.title.handIn'), lines: [t('notices.say.handIn')] };
    case 'waits': {
      if (body.what === 'hand_in') {
        // Only what the queue merged comes with words: why it cannot be taken in here.
        const how = body.text === undefined ? 'byHand' : 'notHere';
        const lines = [t(`notices.say.queue.${how}`), ...written(body.text)];
        return { title: t(`notices.title.queue.${how}`), lines };
      }
      const what = WAITS.find((each) => each === body.what) ?? 'other';
      return { title: t(`notices.title.waits.${what}`), lines: written(body.text) };
    }
    case 'chatFinished':
      return { title: t('notices.title.finished'), lines: written(body.text) };
    case 'leadReplied':
      return { title: t('notices.title.leadReplied'), lines: written(body.text) };
    case 'goalFinished': {
      const text = written(body.text);
      const lines = text.length > 0 ? text : [t('notices.say.goal', { count: body.tasks })];
      return { title: t('notices.title.goalFinished'), lines };
    }
    case 'diskMoved':
      return { title: t('notices.title.disk.moved'), lines: movedLines(body, speech) };
    case 'chatFailed':
      return { title: t('notices.title.chatFailed'), lines: written(body.text) };
    case 'signInNeeded': {
      // One left out is Claude's.
      const { provider = 'claude' } = body;
      const title = downTitle({ provider, problem: 'signed_out' }, t);
      return { title, lines: [t('notices.say.signIn')] };
    }
    case 'memberDown':
      return { title: downTitle(body, t), lines: written(body.text) };
    case 'diskNotMoved': {
      const why = STAYS.find((each) => each === body.why) ?? 'plain';
      const lines = [t(`notices.say.disk.stays.${why}`)];
      return { title: t('notices.title.disk.notMoved'), lines };
    }
    case 'diskNotStarted':
      return { title: t('notices.title.disk.notStarted'), lines: [t('notices.say.disk.goBack')] };
    case 'quotaReached':
      return {
        title: limitTitle('reached', body, t),
        lines: [t('notices.say.until', { time: clock(body.until) })],
      };
    case 'quotaReachedUndated':
      return { title: limitTitle('reached', body, t), lines: [] };
    case 'quotaRestored':
      return {
        title: body.isDesktop
          ? t(`notices.title.quota.restoredDesktop.${windowOf(body.window)}`)
          : limitTitle('restored', body, t),
        lines: body.waiting ? [t('notices.say.unsent', { count: body.waiting })] : [],
      };
    case 'quotaNearlyFull': {
      const parts = [t('notices.say.used', { percent: formatNumber(body.percent, locale) })];
      if (body.resetsAt) parts.push(t('notices.say.until', { time: clock(body.resetsAt) }));
      const lines = [joined(parts, speech)];
      if (body.holds) lines.push(t('notices.say.holds'));
      return { title: limitTitle('nearlyFull', body, t), lines };
    }
    case 'filesLow': {
      const lines = [
        t('notices.say.files', {
          percent: formatNumber(body.percent, locale),
          open: formatNumber(body.open, locale),
          limit: formatNumber(body.limit, locale),
        }),
      ];
      const programs = body.programs.map((name) => plainLine(name, 40)).filter((name) => name);
      if (programs.length > 0) {
        lines.push(t('notices.say.filesMost', { programs: formatList(programs, locale) }));
      }
      return { title: t('notices.title.filesLow'), lines };
    }
    case 'plugin':
      return { title: plainParagraphs(body.title, MOST_TITLE), lines: written(body.text) };
    case 'hidden': {
      const { group } = notice;
      const known = group === 'needsYou' || group === 'finished' || group === 'failed';
      return { title: t(`notices.title.hidden.${known ? group : 'other'}`), lines: [] };
    }
  }
}

/** Why it is worth another look, such as a time it is due by. */
export function reminderLine(
  reminder: DeskNoticeReminder | undefined,
  { t, locale, now }: Speech,
): string | null {
  if (!reminder) return null;
  if (reminder.kind === 'due') {
    const time = formatClockTime(reminder.due, now, locale);
    return reminder.stage === 'overdue'
      ? t('notices.due.overdue', { time })
      : t('notices.due.soon', { time });
  }
  const { minutes } = reminder;
  if (minutes < 60) return t('notices.due.waited', { minutes });
  return t('notices.due.waitedHours', { hours: Math.floor(minutes / 60) });
}
