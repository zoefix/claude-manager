// A piece of news (`newsLines.ts`) in the person's language: the sentence that says it, and the
// shorter ones that go with it.
import type { TFunction } from 'i18next';
import { nestQuotes, spacedName, tightenPunctuation, wrapperIn } from '@/lib/quotes';
import type { NewsFiles, NewsRest, NewsRole, NewsSaid } from './newsLines';

const VERDICTS: ReadonlySet<string> = new Set(['ready', 'fix_then_merge']);

/** The first is what happened; the rest say more of it. */
export function newsSentences(
  said: NewsSaid,
  t: TFunction,
  clock: (at: string) => string,
): string[] {
  const wrapper = wrapperIn(t('crewRail.quoted', { title: '' }));
  /** Names stand apart from Chinese and Japanese words; quoted words' own quotes step down. */
  const named = (values: Record<string, unknown>) => {
    const put: Record<string, unknown> = { ...values };
    for (const key of [
      'member',
      'who',
      'to',
      'verifier',
      'window',
      'time',
      'resets',
      'branch',
      'into',
    ]) {
      const value = put[key];
      if (typeof value === 'string') put[key] = spacedName(value);
    }
    for (const key of ['title', 'goal', 'one', 'other', 'plugin']) {
      const value = put[key];
      if (typeof value === 'string') put[key] = nestQuotes(value, wrapper);
    }
    return put;
  };
  const tasksWait = (count: number) => (count > 0 ? [t('crew.news.tasksWait', { count })] : []);
  const listed = (names: readonly string[]) => names.join(t('chat.tools.join'));
  const who = (worker: string, members: readonly string[]) =>
    members.length === 0 ? worker : t('crew.news.who', { worker, members: listed(members) });
  /** Of a model family's limit, the family is named, and the account's cards that go on. */
  const rester = (rest: NewsRest) =>
    who(
      rest.family
        ? t('crew.news.family', {
            worker: spacedName(rest.worker),
            family: spacedName(rest.family),
          })
        : rest.worker,
      rest.members,
    );
  /** Files a board post names, and how many more. */
  const filesOf = (said: NewsFiles) =>
    said.moreFiles
      ? t('crew.news.board.moreFiles', { files: listed(said.files), count: said.moreFiles })
      : listed(said.files);
  const verdictOf = (verdict: string | undefined) => {
    if (verdict === undefined) return t('crew.news.board.noVerdict');
    return VERDICTS.has(verdict)
      ? t(`crewTask.review.verdict.${verdict as 'ready' | 'fix_then_merge'}`)
      : verdict;
  };
  /** A writer on the board: a member by its card, or the person, the pilot or the system. */
  const writer = (said: { member: string; role?: NewsRole }) =>
    said.role ? t(`crew.news.board.role.${said.role}`) : said.member;
  const othersWork = (rest: NewsRest) =>
    rest.others && rest.others.length > 0
      ? [t('crew.news.othersWork', { cards: listed(rest.others) })]
      : [];
  const sentences = ((): string[] => {
    switch (said.kind) {
      case 'question':
      case 'approval':
      case 'approvalSame':
        return [t(`crew.news.${said.kind}`, named({ member: said.member, title: said.title }))];
      case 'done': {
        const verdict = said.verdict;
        return [
          t(`crew.news.done.${said.how}`, named({ member: said.member, title: said.title })),
          ...(said.variant && said.of
            ? [t('crew.news.variant', { variant: said.variant, of: said.of })]
            : []),
          ...(verdict
            ? [
                t('crew.news.verdict', {
                  verdict: VERDICTS.has(verdict)
                    ? t(`crewTask.review.verdict.${verdict as 'ready' | 'fix_then_merge'}`)
                    : verdict,
                  count: said.comments ?? 0,
                }),
              ]
            : []),
        ];
      }
      case 'stopped':
        return [
          t(
            'crew.news.stopped',
            named({
              member: said.member,
              title: said.title,
              reason: t(`crew.news.stop.${said.reason}`),
            }),
          ),
        ];
      case 'stoppedByPlugin':
        return [
          t(
            'crew.news.stopped',
            named({
              member: said.member,
              title: said.title,
              reason: t('crew.news.stop.by_plugin', named({ plugin: said.plugin })),
            }),
          ),
        ];
      case 'pausedByPlugin':
      case 'resumedByPlugin':
      case 'watchCancelledByPlugin':
        return [t(`crew.news.${said.kind}`, named({ plugin: said.plugin }))];
      case 'stuckGone':
        return [t('crew.news.stuckGone', named({ title: said.title, member: said.member }))];
      case 'stuckDiscarded':
        return [t('crew.news.stuckDiscarded', named({ title: said.title, count: said.count }))];
      case 'resting':
        return [
          t('crew.news.resting', named({ who: rester(said), time: clock(said.until) })),
          ...othersWork(said),
          ...tasksWait(said.count),
        ];
      case 'restingUnknown':
      case 'unavailable':
        return [
          t(`crew.news.${said.kind}`, named({ who: rester(said) })),
          ...othersWork(said),
          ...tasksWait(said.count),
        ];
      case 'memberBack':
        return [
          t('crew.news.memberBack', named({ who: rester(said) })),
          ...(said.count > 0 ? [t('crew.news.tasksGoOn', { count: said.count })] : []),
        ];
      case 'lineupApplied':
        return [t('crew.news.lineupApplied', { cards: listed(said.cards.split(', ')) })];
      case 'movedIn':
        return [t('crew.news.movedIn', named({ title: said.title, count: said.count }))];
      case 'jobExited':
        return [t('crew.news.jobExited', { code: said.code })];
      case 'handInMerged':
        return [
          said.commit
            ? t('crew.news.handInMergedAs', named({ title: said.title, commit: said.commit }))
            : t('crew.news.handInMerged', named({ title: said.title })),
        ];
      case 'handInRejected':
      case 'handInWithdrawn':
      case 'handInWaits':
      case 'review':
        return [t(`crew.news.${said.kind}`, named({ title: said.title }))];
      case 'handInReturned':
        return [
          t(
            'crew.news.handInReturned',
            named({ title: said.title, member: said.member, round: said.round, of: said.of }),
          ),
        ];
      case 'handInKept':
        return [
          t(
            `crew.news.handInKept.${said.why}`,
            named({ title: said.title, member: said.member, times: said.times ?? 0 }),
          ),
        ];
      case 'silent':
        return [
          t(
            'crew.news.silent',
            named({ member: said.member, title: said.title, minutes: said.minutes }),
          ),
        ];
      case 'quota': {
        const values = named({
          who: who(said.worker, said.members),
          percent: said.percent,
          window: t(`crew.news.window.${said.window}`),
          ...(said.resets ? { time: clock(said.resets) } : {}),
        });
        return [
          t(said.resets ? 'crew.news.quotaResets' : 'crew.news.quota', values),
          t(said.isHeld ? 'crew.news.quotaHeld' : 'crew.news.quotaStarts'),
        ];
      }
      case 'quotaRunsOut': {
        const window = t(`crew.news.window.${said.window}`);
        const values = named({
          who: who(said.worker, said.members),
          window: said.windowName
            ? t('crew.news.windowOf', { name: said.windowName, window })
            : window,
          time: clock(said.runsOutAt),
          ...(said.resets ? { resets: clock(said.resets) } : {}),
        });
        const room = said.room;
        return [
          t(said.resets ? 'crew.news.quotaRunsOutResets' : 'crew.news.quotaRunsOut', values),
          ...(room === undefined
            ? []
            : [
                room.length > 0
                  ? t('crew.news.quotaRoom', { cards: listed(room) })
                  : t('crew.news.quotaNoRoom'),
              ]),
        ];
      }
      case 'variantsMerged':
      case 'variantsSettled':
        return [t(`crew.news.${said.kind}`, named({ title: said.title, count: said.count }))];
      case 'outsideScope':
        return [t('crew.news.outsideScope', named({ member: said.member, title: said.title }))];
      case 'chatsBusy':
        return [t('crew.news.chatsBusy', { count: said.count })];
      case 'boardQuestion': {
        const meant = said.meantFor ?? t('crew.news.board.owner');
        return [
          t('crew.news.board.question', named({ member: writer(said) })),
          ...(said.why === 'named'
            ? []
            : [t(`crew.news.board.why.${said.why}`, named({ member: meant }))]),
          ...(said.fromText ? [t('crew.news.board.fromText')] : []),
        ];
      }
      case 'boardPost':
        return [
          t('crew.news.board.post', named({ member: writer(said) })),
          ...(said.left ? [t('crew.news.board.left', { count: said.left })] : []),
          ...(said.fromText ? [t('crew.news.board.fromText')] : []),
        ];
      case 'verify': {
        const values = named({
          verifier: said.verifier,
          title: said.title,
          ...(said.member ? { member: said.member } : {}),
          round: said.round ?? 0,
        });
        const step = {
          started: 'started',
          waiting: 'waiting',
          passed: 'passed',
          sent_back: 'sentBack',
          to_lead: 'toLead',
        } as const;
        return [t(`crew.news.verify.${step[said.step]}`, values)];
      }
      case 'noProgress':
        return [
          t(
            'crew.news.noProgress',
            named({ member: said.member, title: said.title, turns: said.turns }),
          ),
        ];
      case 'boardAnswered':
        return [t('crew.news.board.answered', named({ member: writer(said) }))];
      case 'boardSettled':
        return [t('crew.news.board.settled', { names: listed(said.names), count: said.count })];
      case 'boardBraked':
        return [t('crew.news.board.braked', named({ turns: said.turns, time: clock(said.until) }))];
      case 'boardLine':
        return [t('crew.news.board.line')];
      case 'boardMerged':
        return [t('crew.news.board.merged', named({ title: said.title, count: said.count }))];
      case 'boardLanded':
        return [
          t(
            'crew.news.board.landed',
            named({ goal: said.goal, into: said.into, count: said.count }),
          ),
        ];
      case 'boardOverlap':
      case 'postOverlap':
        return [
          t(
            `crew.news.board.${said.kind === 'boardOverlap' ? 'overlap' : 'postOverlap'}`,
            named({ one: said.one, other: said.other, files: filesOf(said) }),
          ),
        ];
      case 'postMerged':
        return [
          t(
            'crew.news.board.postMerged',
            named({ title: said.title, branch: said.branch, files: filesOf(said) }),
          ),
        ];
      case 'postGoalMerged':
      case 'postHandoff':
        return [t(`crew.news.board.${said.kind}`, named({ title: said.title }))];
      case 'postLanded':
        return [
          t(
            'crew.news.board.postLanded',
            named({ goal: said.goal, into: said.into, files: filesOf(said) }),
          ),
        ];
      case 'reviewVerdict':
        return [
          t(
            'crew.news.board.reviewVerdict',
            named({
              who: said.reviewer,
              title: said.title,
              verdict: verdictOf(said.verdict),
              round: said.round,
            }),
          ),
        ];
      case 'reviewSentBack':
        return [
          t(
            'crew.news.board.reviewSentBack',
            named({
              who: said.reviewer,
              title: said.title,
              count: said.comments,
              round: said.round,
            }),
          ),
        ];
      case 'reviewNote':
      case 'reviewFixed':
        return [
          t(
            `crew.news.board.${said.kind}`,
            named({ who: said.reviewer, title: said.title, round: said.round }),
          ),
        ];
      case 'reviewRoundsOver':
        return [
          t('crew.news.board.reviewRoundsOver', named({ who: said.reviewer, title: said.title })),
        ];
      case 'merges':
        return [
          t(said.isRest ? 'crew.news.mergesRest' : 'crew.news.mergesLost', {
            merged: said.merged,
            count: said.count,
          }),
        ];
      case 'ruleDecided':
        return [t(`crew.news.ruleDecided.${said.decision}`)];
      case 'nextAccount':
        return [
          t(
            said.isNearly ? 'crew.news.nextAccountNearly' : 'crew.news.nextAccount',
            named({
              who: who(said.worker, said.members),
              title: said.title,
              to: who(said.to, said.toMembers),
            }),
          ),
        ];
      case 'watchAgain':
      case 'watchEnded':
        return [t(`crew.news.${said.kind}`, { count: said.count })];
      default:
        return [t(`crew.news.${said.kind}`)];
    }
  })();
  return sentences.map(tightenPunctuation);
}
