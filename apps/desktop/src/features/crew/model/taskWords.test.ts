import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type {
  CrewActivityKind,
  CrewClosedHow,
  CrewMember,
  CrewProblem,
  CrewQuestionKind,
  CrewStopReason,
  CrewTask,
  CrewTaskState,
  CrewWait,
  CrewWorker,
  PluginActor,
  TeamMemberRef,
} from '@/ipc/types';
import { rowLine, taskLine, type WordContext, waitWords } from './taskWords';

const AT = '2026-12-01T06:30:00.000Z';
const TIDY: PluginActor = { id: 'p1', slug: 'tidy', name: 'Tidy' };

function task(state: CrewTaskState, patch: Partial<CrewTask> = {}): CrewTask {
  return {
    id: 't00009',
    goal: 'o00001',
    project: 'g1cmdv',
    title: '登入頁',
    member: 'm3back',
    memberName: '後端',
    worker: { agent: 'a1cx' },
    workerName: 'Codex',
    state,
    next: 'itself',
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    createdAt: AT,
    since: AT,
    ...patch,
  };
}

const worker: CrewWorker = {
  worker: { agent: 'a1cx' },
  name: 'Codex',
  kind: 'codex',
  state: 'ready',
  running: [],
  isLive: true,
};

const member: CrewMember = {
  id: 'm3back',
  name: '後端',
  avatar: { kind: 'icon', icon: 'code', color: 'blue' },
  worker: { agent: 'a1cx' },
  workerName: 'Codex',
  seats: 2,
};

function context(patch: Partial<WordContext> = {}): WordContext {
  return {
    titleOf: (id) => ({ t00001: '資料表', t00002: '權杖' })[id],
    memberOf: () => member,
    workerOf: () => worker,
    clock: () => '14:30',
    isPaused: false,
    ...patch,
  };
}

const t = i18n.t.bind(i18n);
const line = (of: CrewTask, patch: Partial<WordContext> = {}) =>
  taskLine(of, context(patch), t).text;
const tone = (of: CrewTask) => taskLine(of, context(), t).tone;

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('a task at work', () => {
  it.each<[CrewActivityKind, string | undefined, string]>([
    ['starting', undefined, '準備中'],
    ['thinking', undefined, '思考中'],
    ['thinking', '在調深色', '在調深色'],
    ['command', 'cargo test', '執行 cargo test'],
    ['command', undefined, '執行指令'],
    ['tool', 'SignIn.tsx', '處理 SignIn.tsx'],
    ['tool', 'Edit .../features/auth/SignIn.tsx', '正在編輯 SignIn.tsx'],
    ['tool', 'mcp__task__ask', '正在提問'],
    ['tool', 'TodoWrite', '使用工具'],
    ['tool', undefined, '使用工具'],
    ['retrying', undefined, '剛才出錯，正在接著試'],
    ['retrying', 'overloaded', '剛才出錯，正在接著試'],
    [
      'retrying',
      "Claude Code did not get ready in time after it started: The account's Linux is too busy to start this now; it is tried again later",
      '沙箱很忙，稍後自動重試',
    ],
  ])('%s %s says 「%s」', (kind, text, words) => {
    const of = task('working', { activity: { kind, since: AT, ...(text ? { text } : {}) } });
    expect(line(of)).toBe(words);
    expect(tone(of)).toBe('live');
  });

  it('says so when nothing is known of it yet, and that it pauses after its step', () => {
    expect(line(task('working'))).toBe('進行中');
    expect(line(task('working'), { isPaused: true })).toBe('做完這一步就暫停');
  });

  it('keeps a command over several lines on one', () => {
    expect(
      line(task('working', { activity: { kind: 'command', text: 'cargo\n  test', since: AT } })),
    ).toBe('執行 cargo test');
  });
});

describe('a task that waits', () => {
  const waits = (wait: CrewWait | undefined, patch: Partial<CrewTask> = {}) =>
    task('waiting', { ...(wait ? { wait } : {}), ...patch });

  it.each<[CrewWait | undefined, string]>([
    [{ reason: 'dependency', tasks: ['t00001'] }, '等「資料表」'],
    [{ reason: 'dependency', tasks: ['t00001', 't00002'] }, '等「資料表」等 2 個任務'],
    [{ reason: 'dependency', tasks: ['t99999'] }, '等前面 1 個任務'],
    [{ reason: 'seat' }, '等後端有空'],
    [{ reason: 'resting', until: AT }, 'Codex 休息到 14:30'],
    [{ reason: 'resting' }, 'Codex 休息中'],
    [{ reason: 'memory' }, '記憶體不夠，空出來就開始'],
    [{ reason: 'memory', short: 'computer' }, '這台電腦記憶體不夠，空出來就開始'],
    [{ reason: 'memory', short: 'linux' }, 'Codex 的記憶體不夠，可在帳號設定調高'],
    [{ reason: 'memory', short: 'connections' }, 'Codex 的 MCP 連線滿了，空出來就開始'],
    [{ reason: 'memory', short: 'files' }, '這台電腦開啟的檔案快到上限，降下來就開始'],
    [{ reason: 'capacity', capacity: '建置' }, '等「建置」名額'],
    [{ reason: 'capacity' }, '等名額'],
    [{ reason: 'paused' }, '全部暫停中'],
    [undefined, '排隊中'],
  ])('%j says 「%s」', (wait, words) => {
    expect(line(waits(wait))).toBe(words);
    expect(tone(waits(wait))).toBe('quiet');
  });

  it('is 駕駛員’s to handle once what it waits for stopped', () => {
    expect(line(waits({ reason: 'dependency', tasks: ['t00001'] }, { next: 'lead' }))).toBe(
      '「資料表」停下了，等駕駛員處理',
    );
  });

  it('says the person holds its member rather than that it is busy', () => {
    const held = { ...member, isHeld: true };
    expect(line(waits({ reason: 'seat' }), { memberOf: () => held })).toBe('後端已暫停');
  });

  it('names the plugin that holds its member, or that paused all work', () => {
    const held = { ...member, isHeld: true, heldBy: TIDY };
    expect(line(waits({ reason: 'seat' }), { memberOf: () => held })).toBe(
      '後端已被插件「Tidy」暫停',
    );
    expect(line(waits({ reason: 'paused' }), { isPaused: true, pausedBy: TIDY })).toBe(
      '插件「Tidy」暫停了全部工作',
    );
  });

  it.each<[CrewProblem | undefined, string]>([
    ['signed_out', 'Codex 要重新登入'],
    ['program_missing', '找不到 Codex 的程式'],
    ['version_not_allowed', '組織不允許 Codex 用這個版本'],
    ['cannot_start', 'Codex 啟動不了'],
    [undefined, 'Codex 現在不能用'],
  ])('a worker that is unavailable (%s) says 「%s」', (problem, words) => {
    const gone: CrewWorker = { ...worker, state: 'unavailable', ...(problem ? { problem } : {}) };
    expect(line(waits({ reason: 'resting' }), { workerOf: () => gone })).toBe(words);
  });

  it.each<[CrewProblem | undefined, string]>([
    ['signed_out', 'Work 的 Codex 要重新登入'],
    ['needs_authorization', 'Work 的 Codex 要授權一次'],
    ['program_missing', '找不到 Work 的 Codex 的程式'],
    ['version_not_allowed', '組織不允許 Work 的 Codex 用這個版本'],
    ['cannot_start', 'Work 的 Codex 啟動不了'],
    ['org_settings', 'Work 的 Codex 載入不了組織要求的設定'],
    [undefined, 'Work 的 Codex 現在不能用'],
  ])('says which of its account’s two is unavailable (%s): 「%s」', (problem, words) => {
    const gone: CrewWorker = { ...worker, state: 'unavailable', ...(problem ? { problem } : {}) };
    const says = (of: TeamMemberRef, workerName: string) =>
      line(waits({ reason: 'resting' }, { worker: of, workerName }), { workerOf: () => gone });
    // Whether or not the account has the other one too, which its name tells.
    expect(says({ codex: 'a1' }, 'Work · Codex')).toBe(words);
    expect(says({ codex: 'a1' }, 'Work')).toBe(words);
    expect(says({ account: 'a1' }, 'Work')).toBe(words.replace('Codex', 'Claude'));
  });

  it('reads the same for several that share a row', () => {
    expect(waitWords(waits({ reason: 'capacity', capacity: '建置' }), context(), t)).toBe(
      '等「建置」名額',
    );
  });

  it('is the person’s when only they can unblock it', () => {
    expect(tone(waits({ reason: 'resting' }, { next: 'you' }))).toBe('you');
  });
});

describe('a task that waits, right beside who does it', () => {
  const NAMES = { memberName: '串接', worker: { codex: 'a1' }, workerName: 'Work · Codex' };
  const beside = (wait: CrewWait, patch: Partial<CrewTask> = {}, more: Partial<WordContext> = {}) =>
    line(task('waiting', { wait, ...NAMES, ...patch }), { isBesideName: true, ...more });

  it.each<[CrewWait, string]>([
    [{ reason: 'seat' }, '等它有空'],
    [{ reason: 'resting', until: AT }, '休息到 14:30'],
    [{ reason: 'resting' }, '休息中'],
    [{ reason: 'memory' }, '記憶體不夠，空出來就開始'],
    [{ reason: 'memory', short: 'linux' }, '記憶體不夠，可在帳號設定調高'],
    [{ reason: 'memory', short: 'connections' }, 'MCP 連線滿了，空出來就開始'],
    [{ reason: 'folder' }, '還不能用專案的資料夾'],
    [{ reason: 'quota' }, '額度快用完了'],
    [{ reason: 'quota', until: AT }, '額度快用完了，14:30 恢復'],
  ])('names nobody again: %j says 「%s」', (wait, words) => {
    expect(beside(wait)).toBe(words);
  });

  it('nor who holds its member', () => {
    const memberOf = () => ({ ...member, isHeld: true });
    expect(beside({ reason: 'seat' }, {}, { memberOf })).toBe('已暫停');
    const heldBy = () => ({ ...member, isHeld: true, heldBy: TIDY });
    expect(beside({ reason: 'seat' }, {}, { memberOf: heldBy })).toBe('已被插件「Tidy」暫停');
  });

  it('says which agent has to sign in where the name does not', () => {
    const workerOf = (): CrewWorker => ({ ...worker, state: 'unavailable', problem: 'signed_out' });
    const says = (patch: Partial<CrewTask>) => beside({ reason: 'resting' }, patch, { workerOf });
    expect(says({})).toBe('要重新登入');
    expect(says({ workerName: 'Work' })).toBe('Codex 要重新登入');
    expect(says({ worker: { account: 'a1' }, workerName: 'Work' })).toBe('Claude 要重新登入');
    expect(says({ worker: { agent: 'a1cx' }, workerName: 'Codex' })).toBe('要重新登入');
  });

  it.each(['zh-CN', 'ja', 'en'])('has words of its own for each in %s', (language) => {
    const say = i18n.getFixedT(language);
    const waits: CrewWait[] = [
      { reason: 'seat' },
      { reason: 'resting', until: AT },
      { reason: 'memory', short: 'linux' },
      { reason: 'memory', short: 'connections' },
      { reason: 'folder' },
      { reason: 'quota' },
      { reason: 'quota', until: AT },
    ];
    const here = context({ isBesideName: true });
    const said = waits.map((wait) => taskLine(task('waiting', { wait, ...NAMES }), here, say).text);
    for (const words of said) expect(words).not.toMatch(/Work|Codex|串接|[{}]|beside/i);
    expect(new Set(said).size).toBe(said.length);
  });
});

describe('a task that asks', () => {
  const question = { id: 'q1', text: '寄信還是\n簡訊？', at: AT };

  it('says what it asks and whom', () => {
    const yours = task('asking', { next: 'you', question: { ...question, to: 'you' } });
    expect(line(yours)).toBe('問你：寄信還是 簡訊？');
    expect(tone(yours)).toBe('you');
    const leads = task('asking', { next: 'lead', question: { ...question, to: 'lead' } });
    expect(line(leads)).toBe('問駕駛員：寄信還是 簡訊？');
    expect(tone(leads)).toBe('quiet');
  });

  it('is brief where the question stands beside it', () => {
    const yours = task('asking', { next: 'you', question: { ...question, to: 'you' } });
    expect(taskLine(yours, context(), t, true).text).toBe('等你回答');
    const leads = task('asking', { next: 'lead', question: { ...question, to: 'lead' } });
    expect(taskLine(leads, context(), t, true).text).toBe('等駕駛員回答');
  });

  it.each<[CrewQuestionKind, TeamMemberRef, 'you' | 'lead', string]>([
    ['question', { codex: 'a1' }, 'you', '在對話裡問了一件事，等你回答'],
    // Only the person can answer it, whoever it was put to.
    ['question', { codex: 'a1' }, 'lead', '在對話裡問了一件事，等你回答'],
    ['terminal', { codex: 'a1' }, 'you', '在對話裡問了一件事，等你回答'],
    ['terminal', { account: 'a1' }, 'you', '在它的終端機裡等你'],
  ])('says where the program itself asks: %s, %o, to %s', (kind, worker, to, words) => {
    expect(line(task('asking', { next: to, worker, question: { ...question, to, kind } }))).toBe(
      words,
    );
  });

  it.each([
    ['zh-CN', '在对话里问了一件事，等你回答'],
    ['en', 'Has a question for you in its conversation'],
    ['ja', '会話の中で質問があり、あなたの回答を待っています'],
  ])('says in %s too that it asks in its conversation', (language, words) => {
    const asked = { ...question, to: 'you', kind: 'question' } as const;
    const asks = task('asking', { next: 'you', worker: { codex: 'a1' }, question: asked });
    expect(taskLine(asks, context(), i18n.getFixedT(language)).text).toBe(words);
  });
});

describe('a task that stopped', () => {
  it.each<[CrewStopReason, string, string]>([
    ['quiet', '停下了，沒有回報', 'danger'],
    ['exited', '程式自己結束了', 'danger'],
    ['error', '連續出錯，停下了', 'danger'],
    ['refused', '服務商拒絕了這個要求', 'danger'],
    ['cannot_start', '啟動不了', 'danger'],
    ['by_lead', '駕駛員停下的', 'quiet'],
    ['by_you', '你停下的', 'quiet'],
    ['update', '更新時停下的', 'quiet'],
  ])('%s says 「%s」', (reason, words, how) => {
    const of = task('stopped', { next: 'lead', stop: { reason } });
    expect(line(of)).toBe(words);
    expect(tone(of)).toBe(how);
    const yours = task('stopped', { next: 'you', stop: { reason } });
    expect(line(yours)).toBe(`${words}，等你處理`);
    expect(tone(yours)).toBe('you');
  });

  it('says whose sign-in ended where that stopped it', () => {
    const stop = { reason: 'error', cause: 'signed_out' } as const;
    const of = (patch: Partial<CrewTask>) => task('stopped', { next: 'lead', stop, ...patch });
    const codex = of({ worker: { codex: 'a1' }, workerName: 'Work · Codex' });
    expect(line(codex)).toBe('Work 的 Codex 要重新登入');
    expect(line(codex, { isBesideName: true })).toBe('要重新登入');
    const claude = of({ worker: { account: 'a1' }, workerName: 'Work' });
    expect(line(claude)).toBe('Work 的 Claude 要重新登入');
    expect(line(claude, { isBesideName: true })).toBe('Claude 要重新登入');
    expect(line(of({}))).toBe('Codex 要重新登入');
  });

  it('says it stopped when nothing says why', () => {
    expect(line(task('stopped', { next: 'lead' }))).toBe('停下了');
  });

  it('names the plugin that stopped it, a stop someone chose', () => {
    const stop = { reason: 'by_plugin' as const, plugin: TIDY };
    const of = task('stopped', { next: 'lead', stop });
    expect(line(of)).toBe('插件「Tidy」停下的');
    expect(tone(of)).toBe('quiet');
    expect(line(task('stopped', { next: 'you', stop }))).toBe('插件「Tidy」停下的，等你處理');
    expect(line(task('stopped', { next: 'lead', stop: { reason: 'by_plugin' } }))).toBe('停下了');
  });
});

describe('a task that is done', () => {
  const done = (patch: Partial<CrewTask>) => task('done', { next: 'lead', ...patch });

  it('says its report’s first words, else whose move it is', () => {
    expect(line(done({ outcome: 'succeeded', summary: '改好了，測試通過。' }))).toBe(
      '改好了，測試通過。',
    );
    expect(line(done({ outcome: 'succeeded' }))).toBe('做完了，等駕駛員收下');
    expect(line(done({ outcome: 'succeeded', next: 'you' }))).toBe('做完了，等你決定');
    expect(tone(done({ outcome: 'succeeded' }))).toBe('ok');
  });

  it('says it did not work out', () => {
    expect(line(done({ outcome: 'failed', summary: '缺權限' }))).toBe('沒做成：缺權限');
    expect(line(done({ outcome: 'failed' }))).toBe('沒做成');
    expect(tone(done({ outcome: 'failed' }))).toBe('danger');
  });
});

describe('a closed task', () => {
  it.each<[CrewClosedHow, string]>([
    ['merged', '已合併'],
    ['accepted', '已收下'],
    ['kept', '已結束，分支留著'],
    ['discarded', '已丟掉'],
  ])('%s says 「%s」', (how, words) => {
    const of = task('closed', { next: 'nobody', closed: { how, by: 'lead', at: AT } });
    expect(line(of)).toBe(words);
    expect(tone(of)).toBe('quiet');
  });

  it('says it ended when nothing says how', () => {
    expect(line(task('closed', { next: 'nobody' }))).toBe('已結束');
  });
});

it('never shows a task’s id', () => {
  const id = /\bt[a-z0-9]{5}\b/;
  const waits: CrewWait[] = [
    { reason: 'dependency', tasks: ['t00001', 't99999'] },
    { reason: 'dependency', tasks: ['t99999'] },
  ];
  for (const wait of waits) expect(line(task('waiting', { wait }))).not.toMatch(id);
});

describe('a task’s line in the rail', () => {
  const row = (of: CrewTask, patch: Partial<WordContext> = {}, isInTray = false) =>
    rowLine(of, context(patch), t, isInTray);

  it('says what it is doing in its own words, the raw step in a tooltip', () => {
    const of = task('working', {
      summary: '登入表單做好了，\n正在調深色',
      activity: { kind: 'command', text: 'cargo test', since: AT },
    });
    expect(row(of)).toMatchObject({
      text: '登入表單做好了， 正在調深色',
      tone: 'live',
      detail: '執行 cargo test',
    });
  });

  it('stays plain while it has no words of its own', () => {
    const of = task('working', { activity: { kind: 'tool', text: 'SignIn.tsx', since: AT } });
    expect(row(of)).toMatchObject({ text: '進行中', detail: '處理 SignIn.tsx' });
    expect(row(task('working')).detail).toBeUndefined();
  });

  it('keeps saying that it starts, retries or pauses', () => {
    const starting = task('working', { activity: { kind: 'starting', since: AT } });
    expect(row(starting).text).toBe('準備中');
    const retrying = task('working', { activity: { kind: 'retrying', since: AT } });
    expect(row(retrying).text).toBe('剛才出錯，正在接著試');
    expect(row(task('working'), { isPaused: true }).text).toBe('做完這一步就暫停');
  });

  it('does not say a stop waits for the person where it already stands as waiting for them', () => {
    const of = task('stopped', { next: 'you', stop: { reason: 'refused' } });
    expect(row(of, {}, true).text).toBe('服務商拒絕了這個要求');
    expect(row(of).text).toBe('服務商拒絕了這個要求，等你處理');
  });
});

describe('the newer waits, stops and hand-ins', () => {
  const row = (of: CrewTask) => rowLine(of, context(), t);

  it.each<[CrewWait, string]>([
    [{ reason: 'quota' }, 'Codex 的額度快用完了'],
    [{ reason: 'quota', until: AT }, 'Codex 的額度快用完了，14:30 恢復'],
    [{ reason: 'chats' }, '等對話空位'],
    [{ reason: 'condition', condition: { kind: 'time', at: AT } }, '等到 14:30'],
    [
      { reason: 'condition', condition: { kind: 'file', path: '/a/b/dist.zip' } },
      '等 dist.zip 出現',
    ],
    [
      {
        reason: 'condition',
        condition: { kind: 'files', paths: ['/a/b/a.done', '/a/b/b.done', '/a/c.done'] },
      },
      '等 a.done 或另外 2 個檔案出現',
    ],
    [
      { reason: 'condition', condition: { kind: 'files', paths: ['/a/b/a.done'] } },
      '等 a.done 出現',
    ],
    [{ reason: 'condition', condition: { kind: 'files', paths: [] } }, '等條件成立'],
    [
      { reason: 'condition', condition: { kind: 'log', path: '/a/ci.log', contains: '「OK」' } },
      '等 ci.log 出現「『OK』」',
    ],
    [{ reason: 'condition' }, '等條件成立'],
    [{ reason: 'hand_in', tasks: ['t00001'] }, '等「資料表」交件合併'],
    [{ reason: 'hand_in', tasks: ['t99999'] }, '等前面的交件合併'],
  ])('%o says 「%s」', (wait, words) => {
    expect(line(task('waiting', { wait }))).toBe(words);
  });

  it('leads a waiting row with its place and when it may start, the holders in a tooltip', () => {
    const wait: CrewWait = {
      reason: 'seat',
      position: 2,
      queue: 3,
      eta: AT,
      holders: ['t00001', 't00002'],
    };
    const shown = row(task('waiting', { wait }));
    expect(shown.text).toBe('排第 2／3 · 約 14:30 開始 · 等後端有空');
    expect(shown.detail).toContain('目前佔用：「資料表」，「權杖」');
  });

  it('leads a row waiting for a conversation with its place in that line', () => {
    const wait: CrewWait = { reason: 'chats', position: 3, queue: 5 };
    expect(row(task('waiting', { wait })).text).toBe('排第 3／5 · 等對話空位');
    const first: CrewWait = { reason: 'chats', position: 1, queue: 1 };
    expect(row(task('waiting', { wait: first })).text).toBe('排第 1 · 等對話空位');
  });

  it('says what was known of a stop over its kind, the program’s words in a tooltip', () => {
    const stop = { reason: 'error', cause: 'context_full', detail: 'context_length' } as const;
    const shown = row(task('stopped', { next: 'lead', stop }));
    expect(shown.text).toBe('對話太長，接不下去');
    expect(shown.detail).toContain('context_length');
  });

  it.each([
    ['disk_moving', '要用的沙箱正在搬移'],
    ['disk_missing', '讀不到沙箱所在的磁碟'],
  ] as const)('says of a stop for %s what became of the sandbox', (cause, words) => {
    const stop = { reason: 'cannot_start', cause, detail: 'Linux disk' } as const;
    const shown = row(task('stopped', { next: 'lead', stop }));
    expect(shown.text).toBe(words);
    expect(shown.detail).toContain('Linux disk');
  });

  it('words Claude Manager’s own questions', () => {
    const question = {
      id: 'q1',
      text: 'May I run it?',
      to: 'you',
      at: AT,
      kind: 'command',
      command: 'pnpm i',
    } as const;
    const shown = row(task('asking', { next: 'you', question }));
    expect(shown.text).toBe('要執行指令，等你核准');
    expect(shown.detail).toContain('pnpm i');
  });

  it.each<[Partial<CrewTask>, string]>([
    [{ handIn: { state: 'sending', commit: 'a', at: AT } }, '交件中'],
    [{ handIn: { state: 'queued', position: 2, commit: 'a', at: AT } }, '已交件，排第 2'],
    [{ handIn: { state: 'verifying', commit: 'a', at: AT } }, '合併前驗證中'],
    [{ handIn: { state: 'merged', commit: 'a', at: AT }, settledAt: AT }, '已合併'],
    [
      { handIn: { state: 'merged', reason: 'not here yet', commit: 'a', at: AT }, settledAt: AT },
      '佇列已合併，等這台電腦接上',
    ],
    [
      { handIn: { state: 'rejected', reason: '測試失敗', commit: 'a', at: AT } },
      '交件被退回：測試失敗',
    ],
  ])('a hand-in says 「%#: %s」', (patch, words) => {
    expect(line(task('done', { summary: '做好了', ...patch }))).toBe(words);
  });

  it('asks the person to merge what is merged by hand, and forgets a turned-down report', () => {
    const byHand = { state: 'queued', byHand: true, commit: 'a', at: AT } as const;
    const yours = task('done', { next: 'you', handIn: byHand });
    expect(line(yours)).toBe('已交件，等你合併');
    expect(tone(yours)).toBe('you');
    const rejected = { state: 'rejected', commit: 'a', at: AT } as const;
    const again = task('done', {
      summary: '改好了',
      handIn: rejected,
      settledAt: '2026-12-01T07:00:00.000Z',
    });
    expect(line(again)).toBe('改好了');
  });

  it('says why a merged hand-in is not here yet, until the task goes on and leaves it', () => {
    const handIn = { state: 'merged', reason: 'main lacks 9f1c2ab', commit: 'a', at: AT } as const;
    const stuck = task('done', { summary: '改好了', handIn, settledAt: AT });
    expect(row(stuck).detail).toBe('佇列已合併，等這台電腦接上\nmain lacks 9f1c2ab');
    const again = task('done', {
      summary: '改好了',
      handIn,
      settledAt: '2026-12-01T07:00:00.000Z',
    });
    expect(row(again)).toEqual({ text: '改好了', tone: 'ok' });
  });

  it('lets where it stands say more than the outcome', () => {
    const of = task('done', { outcome: 'failed', standing: 'unverified', summary: '做好了' });
    expect(line(of)).toBe('做好了');
  });
});

describe('a task that waits for an answer on the board', () => {
  const waiting = (from?: string): CrewTask =>
    task('waiting', {
      next: 'member',
      wait: {
        reason: 'condition',
        condition: { kind: 'answer', thread: 'h1', ...(from ? { from } : {}) } as never,
      },
    });

  it('names who it waits for: a member by its card, else 駕駛員', () => {
    expect(
      line(waiting('t00003'), { memberNameOf: (id) => (id === 't00003' ? '後端' : undefined) }),
    ).toBe('等「後端」回覆');
    expect(line(waiting())).toBe('等「駕駛員」回覆');
    expect(line(waiting('t00099'))).toBe('等回覆');
  });
});
