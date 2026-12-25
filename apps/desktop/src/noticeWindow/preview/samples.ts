import type { Color, CrewAdvice, DeskNotice, DeskNoticeBody, DeskNoticeSource } from '@/ipc/types';
import { exchanges } from '../testing/notices';
import type { SampleTexts } from './texts';

// Development only: notices to look at, all of them made up.

const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const inMinutes = (minutes: number) => minutesAgo(-minutes);

function account(name: string, color: Color, chat?: string): DeskNoticeSource {
  return { account: { id: `account-${color}`, name, color }, ...(chat ? { chat } : {}) };
}

const chat = { instance: '0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10', session: 's-1' };

export function samplesOf(texts: SampleTexts): Record<string, DeskNotice> {
  const { briefs } = texts;
  const work = account('Work', 'blue', texts.login);
  const side = account('Side', 'purple', texts.imports);
  const lab = account(texts.lab, 'teal', texts.speed);
  const longNamed = account('Research and development', 'teal');
  const lead: DeskNoticeSource = {
    member: {
      name: texts.lead,
      isLead: true,
      card: {
        project: 'p',
        member: 'm',
        avatar: { kind: 'icon', icon: 'lead', color: 'orange' },
      },
    },
    goal: texts.exports,
  };
  const make = (
    id: string,
    source: DeskNoticeSource,
    what: string,
    body: DeskNoticeBody,
    more: Partial<DeskNotice> = {},
  ): DeskNotice => ({
    id,
    group: 'needsYou',
    at: minutesAgo(1),
    source,
    brief: { who: source.member?.name ?? source.account?.name ?? 'Claude Manager', what },
    body,
    answer: { kind: 'chatCard', chat, card: id },
    canAllow: false,
    opens: source.goal ? { kind: 'goal', project: 'p', goal: 'g' } : { kind: 'chat', chat },
    ...more,
  });
  const quiet = { group: 'finished', staysSecs: 8, answer: { kind: 'chat', chat } } as const;
  const told = { group: 'computer', staysSecs: 8, answer: undefined } as const;
  const command = (text: string, why?: string, advice?: CrewAdvice): DeskNoticeBody => ({
    kind: 'approval',
    tool: 'Bash',
    text,
    ...(why ? { why } : {}),
    ...(advice ? { advice } : {}),
  });
  const list = [
    make('ask', work, briefs.ask, {
      kind: 'question',
      questions: [{ text: texts.ask, options: [...texts.options], isMulti: false }],
    }),
    make(
      'formats',
      lead,
      briefs.formats,
      {
        kind: 'question',
        questions: [
          {
            text: texts.formats,
            isMulti: true,
            options: [
              { label: 'CSV', isRecommended: true },
              { label: 'Excel', isRecommended: true },
              { label: 'PDF', description: texts.pdf },
            ],
          },
          { text: texts.keepButton, isMulti: false, options: [{ label: 'A' }, { label: 'B' }] },
          { text: texts.when, isMulti: false, options: [] },
        ],
      },
      { at: minutesAgo(3), reminder: { kind: 'due', stage: 'soon', due: inMinutes(20) } },
    ),
    make('longAsk', lead, texts.when, {
      kind: 'question',
      questions: [{ text: texts.longAsk, options: [], isMulti: false }],
    }),
    make('exchanges', work, briefs.ask, exchanges('exchanges').body),
    make(
      'command',
      side,
      briefs.command,
      command('pg_restore --clean --dbname=import_test backup/2026-12-21.dump', texts.restore),
      { canAllow: true },
    ),
    make(
      'crew',
      lead,
      briefs.command,
      command('just release --dry-run', texts.restore, { approve: true }),
      { canAllow: true, answer: { kind: 'crewApproval', task: 't', question: 'q' } },
    ),
    make(
      'long',
      side,
      briefs.command,
      command(
        Array.from({ length: 24 }, (_, i) => `node scripts/import.mjs --batch ${i + 1}`).join('\n'),
      ),
      { openFor: 'tooLong' },
    ),
    make('hiddenCharacters', side, briefs.command, command('rm -rf build\u200b/ && echo done'), {
      openFor: 'hiddenCharacters',
    }),
    make(
      'write',
      work,
      briefs.write,
      { kind: 'approval', tool: 'Edit', text: 'src/login/form.tsx' },
      { openFor: 'writesFiles' },
    ),
    make(
      'plan',
      work,
      briefs.plan,
      // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
      { kind: 'plan', text: texts.plan, then: 'default' },
      { canAllow: true },
    ),
    make(
      'session',
      work,
      briefs.session,
      { kind: 'subSession', title: texts.exports, text: texts.restore },
      { canAllow: true },
    ),
    make(
      'worktree',
      work,
      briefs.session,
      { kind: 'subSession', title: texts.exports, text: texts.restore, isWorktree: true },
      { canAllow: true },
    ),
    make(
      'byHand',
      lead,
      briefs.byHand,
      { kind: 'waits', what: 'hand_in' },
      { answer: undefined, openFor: 'appOnly' },
    ),
    make(
      'notHere',
      lead,
      briefs.notHere,
      { kind: 'waits', what: 'hand_in', text: texts.notHere },
      { answer: undefined, openFor: 'appOnly' },
    ),
    make(
      'merge',
      lead,
      briefs.merge,
      { kind: 'merge', into: 'main' },
      {
        canAllow: true,
        answer: { kind: 'crewMerge', goal: 'g' },
      },
    ),
    make(
      'report',
      lead,
      texts.note,
      { kind: 'report', text: texts.note },
      {
        answer: { kind: 'crewAsk', goal: 'g', ask: 'a' },
      },
    ),
    make(
      'terminal',
      work,
      texts.login,
      { kind: 'terminal' },
      {
        answer: undefined,
        openFor: 'appOnly',
        reminder: { kind: 'waited', minutes: 25 },
      },
    ),
    make(
      'done',
      lab,
      briefs.done,
      { kind: 'chatFinished', text: texts.done },
      {
        ...quiet,
        at: minutesAgo(0),
      },
    ),
    make(
      'signIn',
      account('Work', 'blue', texts.report),
      briefs.signIn,
      { kind: 'signInNeeded', chat },
      { group: 'failed', answer: undefined, at: minutesAgo(2) },
    ),
    make(
      'moved',
      account('Work', 'blue'),
      briefs.moved,
      { kind: 'diskMoved', to: '/Volumes/T7/Claude Manager Linux', freed: 12_400_000_000 },
      { ...quiet, answer: undefined, at: minutesAgo(0) },
    ),
    make(
      'unchecked',
      account('Side', 'purple'),
      briefs.moved,
      { kind: 'diskMoved', to: '/x', isDefault: true, freed: 0, isUnchecked: true },
      { ...quiet, answer: undefined },
    ),
    make(
      'notMoved',
      account('Work', 'blue'),
      briefs.notMoved,
      { kind: 'diskNotMoved', why: 'targetFull' },
      { group: 'failed', answer: undefined },
    ),
    make(
      'notStarted',
      account('Side', 'purple'),
      briefs.notStarted,
      { kind: 'diskNotStarted' },
      { group: 'failed', answer: undefined },
    ),
    make(
      'quota',
      account('Side', 'purple'),
      briefs.quota,
      { kind: 'quotaReached', window: 'five_hour', until: inMinutes(95) },
      told,
    ),
    make(
      'quotaClaude',
      account('Work', 'blue'),
      briefs.quota,
      { kind: 'quotaReached', provider: 'claude', window: 'five_hour', until: inMinutes(95) },
      told,
    ),
    make(
      'quotaCodex',
      account('Work', 'blue'),
      briefs.quota,
      { kind: 'quotaReached', provider: 'codex', window: 'five_hour', until: inMinutes(95) },
      told,
    ),
    make(
      'quotaLongName',
      longNamed,
      briefs.quota,
      { kind: 'quotaReached', window: 'five_hour', until: inMinutes(95) },
      told,
    ),
    make(
      'quotaLongest',
      longNamed,
      briefs.quota,
      {
        kind: 'quotaReached',
        provider: 'claude',
        window: 'seven_day',
        until: inMinutes(4 * 24 * 60),
      },
      told,
    ),
    make(
      'quotaCodexBack',
      account('Work', 'blue', texts.login),
      briefs.quotaCodexBack,
      { kind: 'quotaRestored', provider: 'codex', window: 'seven_day', waiting: 2 },
      { ...told, answer: { kind: 'chat', chat } },
    ),
    make(
      'quotaWorkspace',
      account('Side', 'purple'),
      briefs.quotaWorkspace,
      { kind: 'quotaReachedUndated', provider: 'codex', window: 'workspace' },
      told,
    ),
    make(
      'files',
      {},
      briefs.files,
      {
        kind: 'filesLow',
        percent: 86,
        open: 211_300,
        limit: 245_760,
        programs: ['node', 'Google Chrome', 'cargo'],
      },
      told,
    ),
    make(
      'plugin',
      { plugin: { id: 'weather', slug: 'weather', name: texts.weather } },
      texts.storm,
      { kind: 'plugin', title: texts.storm, text: texts.rain },
      { ...told, group: 'plugin', at: minutesAgo(5) },
    ),
    make(
      'hidden',
      account('Work', 'blue'),
      briefs.hidden,
      { kind: 'hidden' },
      { answer: undefined, openFor: 'contentHidden' },
    ),
  ];
  return Object.fromEntries(list.map((notice) => [notice.id, notice]));
}
