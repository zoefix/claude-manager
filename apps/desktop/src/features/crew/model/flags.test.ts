import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewTask } from '@/ipc/types';
import { type FlagContext, flagsOf, QUIET_AFTER_MS } from './flags';

const NOW = Date.parse('2026-12-01T07:00:00.000Z');
const ago = (ms: number) => new Date(NOW - ms).toISOString();

function task(patch: Partial<CrewTask> = {}): CrewTask {
  return {
    id: 't00009',
    goal: 'o00001',
    project: 'g1cmdv',
    title: '登入頁',
    memberName: '後端',
    worker: { agent: 'a1cx' },
    workerName: 'Codex',
    state: 'working',
    next: 'member',
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    createdAt: ago(0),
    since: ago(0),
    ...patch,
  };
}

const context: FlagContext = {
  titleOf: (id) => ({ t00001: '資料表', t00002: '「舊」權杖' })[id],
  isPaused: false,
  now: NOW,
  span: () => '12 分',
};

const t = i18n.t.bind(i18n);
const texts = (of: CrewTask) => flagsOf(of, context, t).map((flag) => flag.text);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('a row’s marks', () => {
  it('says it is quiet only after long silence, and not while all is paused', () => {
    const quiet = task({ lastOutputAt: ago(QUIET_AFTER_MS + 1000) });
    expect(texts(quiet)).toEqual(['12 分沒有動靜']);
    expect(texts(task({ lastOutputAt: ago(QUIET_AFTER_MS - 1000) }))).toEqual([]);
    expect(flagsOf(quiet, { ...context, isPaused: true }, t)).toEqual([]);
  });

  it('warns of scope trouble by titles, nesting their quotes', () => {
    const flags = flagsOf(
      task({ overlaps: ['t00001', 't00002'], outsideScope: ['a.ts'] }),
      context,
      t,
    );
    expect(flags.map((flag) => [flag.kind, flag.tone])).toEqual([
      ['overlap', 'warn'],
      ['outside', 'warn'],
    ]);
    expect(flags[0]?.detail).toBe('和「資料表」，「『舊』權杖」要改的範圍重疊');
    expect(flags[1]?.detail).toBe('改到範圍以外的檔案：\na.ts');
  });

  it('marks versions, reviews, forks and a build in line', () => {
    const of = task({
      state: 'done',
      variant: { group: 'v1', index: 2, of: 3 },
      review: { of: 't00001', round: 2 },
      forkedFrom: 't00001',
      buildQueue: 1,
      standing: 'unverified',
    });
    expect(texts(of)).toEqual([
      '版本 2／3',
      '第 2 輪審查',
      '未驗證',
      '從「資料表」分支出來',
      '編譯排第 1',
    ]);
    expect(texts({ ...of, state: 'closed' })).toEqual([]);
  });
});

describe('the board’s mark', () => {
  const withBoard = (board: object, patch: Partial<CrewTask> = {}) =>
    task({ ...patch, ...({ board } as Partial<CrewTask>) });

  it('is one mark for what it owes, has not read and waits on', () => {
    const flags = flagsOf(withBoard({ owed: 2, warnings: 1, asked: 1 }), context, t);
    expect(flags).toEqual([
      {
        kind: 'board',
        text: '待答 2 · 警示 1 · 等回覆 1',
        detail: '有 2 個問題等它回答\n1 則警示還沒讀\n它問的 1 個問題還沒有回覆',
        tone: 'warn',
      },
    ]);
  });

  it('is quiet while it only waits on its own question, and gone with nothing open', () => {
    expect(flagsOf(withBoard({ asked: 1 }), context, t)[0]?.tone).toBe('plain');
    expect(texts(withBoard({}))).toEqual([]);
  });

  it('leaves out the question its line already says it waits on', () => {
    const waiting = withBoard(
      { asked: 1 },
      {
        state: 'waiting',
        next: 'member',
        wait: { reason: 'condition', condition: { kind: 'answer', thread: 'h1' } as never },
      },
    );
    expect(texts(waiting)).toEqual([]);
  });
});

describe('a row’s verification mark', () => {
  const VERIFIER = { state: 'pending', member: 'm6test', memberName: '測試' };
  const verified = (verification: Record<string, unknown>) =>
    flagsOf({ ...task({ state: 'done' }), verification } as CrewTask, context, t).filter(
      (flag) => flag.kind === 'verify',
    );

  it('says nothing before the task reports done', () => {
    expect(verified(VERIFIER)).toEqual([]);
  });

  it('says how far it went once it did, in the tone of each state', () => {
    expect(verified({ ...VERIFIER, state: 'verifying' })).toEqual([
      {
        kind: 'verify',
        text: '「測試」驗證中',
        detail: '「測試」在獨立的 worktree 檢查它最新的提交',
        tone: 'plain',
      },
    ]);
    expect(verified({ ...VERIFIER, state: 'passed' })[0]).toMatchObject({ tone: 'ok' });
    expect(verified({ ...VERIFIER, state: 'sent_back', round: 2 })[0]).toMatchObject({
      text: '退回修改，第 2／3 輪',
      tone: 'warn',
    });
  });
});
