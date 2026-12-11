// What a task's row marks beside its line (docs/crew.md): a version of one spec, a review's
// verdict, how far its verification went, how its report stands, where it was forked from, silence, a build in line, a
// restricted sandbox and warnings about its scope.
import type { TFunction } from 'i18next';
import type { CrewReview, CrewTask } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import { answerWait } from '../board/boardModel';
import { verifyStateWords } from '../verify/verifyWords';
import { oneLine, type WordContext } from './taskWords';

export type FlagKind =
  | 'variant'
  | 'review'
  | 'verify'
  | 'standing'
  | 'fork'
  | 'quiet'
  | 'queue'
  | 'restricted'
  | 'overlap'
  | 'outside'
  | 'board';

export type FlagTone = 'plain' | 'warn' | 'ok';

export interface TaskFlag {
  kind: FlagKind;
  text: string;
  /** For its tooltip. */
  detail?: string;
  tone: FlagTone;
}

/** Silence this long while at work is worth saying. */
export const QUIET_AFTER_MS = 10 * 60_000;

/** Files and tasks past these are not named. */
const NAMED = 5;

export interface FlagContext extends Pick<WordContext, 'titleOf' | 'isPaused'> {
  now: number;
  /** How long since `at`, in words. */
  span: (at: string, now: number) => string;
}

/** The tasks' titles, each quoted; undefined when none is known. */
function titlesOf(ids: readonly string[], context: FlagContext, t: TFunction): string | undefined {
  const titles = ids.flatMap((id) => context.titleOf(id) ?? []).slice(0, NAMED);
  if (titles.length === 0) return undefined;
  const wrapper = wrapperIn(t('crewRail.quoted', { title: '' }));
  return titles
    .map((title) => t('crewRail.quoted', { title: nestQuotes(title, wrapper) }))
    .join(t('common.listSeparator'));
}

function reviewFlag(review: CrewReview, context: FlagContext, t: TFunction): TaskFlag {
  const of = titlesOf([review.of], context, t);
  const detail = of ? { detail: t('crewRail.flags.reviews', { title: of }) } : {};
  const flag = (text: string, tone: FlagTone): TaskFlag => ({
    kind: 'review',
    text,
    tone,
    ...detail,
  });
  if (review.isSentBack) return flag(t('crewRail.flags.sentBack'), 'warn');
  if (review.verdict === 'ready') return flag(t('crewRail.flags.ready'), 'ok');
  if (review.verdict === 'fix_then_merge') return flag(t('crewRail.flags.fixFirst'), 'warn');
  return flag(
    review.round > 1
      ? t('crewRail.flags.reviewRound', { round: review.round })
      : t('crewRail.flags.review'),
    'plain',
  );
}

/** What the member said of where it stands, where its line does not say it already. */
function standingFlag(task: CrewTask, t: TFunction): TaskFlag | null {
  if (task.state === 'working') return null;
  switch (task.standing) {
    case 'unverified':
    case 'needs_decision':
      return {
        kind: 'standing',
        text: t(`crewRail.flags.standing.${task.standing}`),
        tone: 'warn',
      };
    case 'waiting_external':
      return {
        kind: 'standing',
        text: t('crewRail.flags.standing.waiting_external'),
        tone: 'plain',
      };
    default:
      return null;
  }
}

function quietFlag(task: CrewTask, context: FlagContext, t: TFunction): TaskFlag | null {
  const since = task.lastOutputAt;
  if (task.state !== 'working' || context.isPaused || since === undefined) return null;
  if (context.now - Date.parse(since) < QUIET_AFTER_MS) return null;
  const step = oneLine(task.lastTool?.text);
  return {
    kind: 'quiet',
    text: t('crewRail.flags.quiet', { span: context.span(since, context.now) }),
    tone: 'plain',
    ...(step ? { detail: t('crewRail.flags.lastStep', { text: step }) } : {}),
  };
}

/**
 * The board in one mark (docs/crew-board.md〈介面〉): questions it owes, warnings it has not read,
 * its own questions not answered yet (unless its line already says it waits for one).
 */
function boardFlag(task: CrewTask, t: TFunction): TaskFlag | null {
  const board = task.board;
  const owed = board?.owed ?? 0;
  const warnings = board?.warnings ?? 0;
  const asked = task.state === 'waiting' && answerWait(task.wait) ? 0 : (board?.asked ?? 0);
  const parts = [
    owed > 0
      ? {
          text: t('crew.board.mark.owed', { count: owed }),
          detail: t('crew.board.mark.owedDetail', { count: owed }),
        }
      : null,
    warnings > 0
      ? {
          text: t('crew.board.mark.warnings', { count: warnings }),
          detail: t('crew.board.mark.warningsDetail', { count: warnings }),
        }
      : null,
    asked > 0
      ? {
          text: t('crew.board.mark.asked', { count: asked }),
          detail: t('crew.board.mark.askedDetail', { count: asked }),
        }
      : null,
  ].filter((part) => part !== null);
  if (parts.length === 0) return null;
  return {
    kind: 'board',
    text: parts.map((part) => part.text).join(' · '),
    detail: parts.map((part) => part.detail).join('\n'),
    tone: owed > 0 || warnings > 0 ? 'warn' : 'plain',
  };
}

/** Where it came from, how it went and what to watch for, in the order a row shows them. */
export function flagsOf(task: CrewTask, context: FlagContext, t: TFunction): TaskFlag[] {
  if (task.state === 'closed') return [];
  const flags: (TaskFlag | null)[] = [];
  const { variant, review, forkedFrom, buildQueue, overlaps = [], outsideScope = [] } = task;
  if (variant) {
    flags.push({
      kind: 'variant',
      text: t('crewRail.flags.variant', { index: variant.index, of: variant.of }),
      detail: t('crewRail.flags.variantDetail', { count: variant.of }),
      tone: 'plain',
    });
  }
  if (review) flags.push(reviewFlag(review, context, t));
  const verified = task.verification ? verifyStateWords(task.verification, t) : null;
  if (verified) {
    const { text, detail, tone } = verified;
    flags.push({ kind: 'verify', text, detail, tone });
  }
  flags.push(standingFlag(task, t));
  flags.push(boardFlag(task, t));
  if (forkedFrom !== undefined) {
    const from = titlesOf([forkedFrom], context, t);
    flags.push({
      kind: 'fork',
      text: from ? t('crewRail.flags.fork', { title: from }) : t('crewRail.flags.forkUnknown'),
      tone: 'plain',
    });
  }
  flags.push(quietFlag(task, context, t));
  if (buildQueue !== undefined && buildQueue > 0) {
    flags.push({
      kind: 'queue',
      text: t('crewRail.flags.queue', { position: buildQueue }),
      tone: 'plain',
    });
  }
  if (task.isRestricted) {
    flags.push({
      kind: 'restricted',
      text: t('crewRail.flags.restricted'),
      detail: t('crewRail.flags.restrictedDetail'),
      tone: 'warn',
    });
  }
  if (overlaps.length > 0) {
    const titles = titlesOf(overlaps, context, t);
    flags.push({
      kind: 'overlap',
      text: t('crewRail.flags.overlap'),
      ...(titles ? { detail: t('crewRail.flags.overlapDetail', { titles }) } : {}),
      tone: 'warn',
    });
  }
  if (outsideScope.length > 0) {
    const files = outsideScope.slice(0, NAMED);
    if (outsideScope.length > NAMED) files.push('…');
    flags.push({
      kind: 'outside',
      text: t('crewRail.flags.outside'),
      detail: `${t('crewRail.flags.outsideDetail')}\n${files.join('\n')}`,
      tone: 'warn',
    });
  }
  return flags.filter((flag) => flag !== null);
}
