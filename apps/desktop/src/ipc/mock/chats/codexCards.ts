// What waits on the person in the preview's conversations with Codex: each call with the card it
// waits on, and what the daemon says there as it gives it, a line at a time in its own Chinese
// and by a code with its values (`cm-chat`'s `codex/approval/line.rs`).
import type {
  Card,
  CardAnswer,
  CardAsk,
  CardState,
  DesktopCardInput,
  FileChange,
  ToolCategory,
  ToolDetail,
} from '@/gen/proto';

export interface SaidLine {
  code?: string;
  params?: Record<string, unknown>;
  text: string;
  in?: 'subject' | 'detail';
}

/** A call as it goes when nothing stops it. */
export interface CodexCall {
  name: string;
  category: ToolCategory;
  target: string;
  input: Record<string, unknown>;
  output: string;
  isFailed?: boolean;
  detail?: ToolDetail;
  fileChange?: FileChange;
  /** What its card says, when it waits on one; `rule` is how the commands it stands for begin. */
  asks?: { detail: string; lines?: readonly SaidLine[]; rule?: string };
}

/** A card that waits, with what the frame says of it. */
export interface WaitingCard extends DesktopCardInput {
  words?: readonly SaidLine[];
}

const TEST = 'npm test -- --run src/auth';
export const TESTED = 'Test Files  3 passed (3)\n     Tests  14 passed (14)\n';
const OLD_LINE = 'if token.is_expired() {';
const NEW_LINE = 'if token.expires_in() < 60 {';
const ANYTHING = '能改这个账号能改的任何文件，也能联网';

const reason = (words: string): SaidLine => ({
  code: 'codex_card_reason',
  params: { reason: words },
  text: `Codex 说：「${words}」`,
});

const ruleOf = (command: string): SaidLine => ({
  code: 'codex_card_rule_prefix',
  params: { command },
  text: `如果选「始终允许」：以后开头是「${command}」的命令都不再问，也不受 Codex 自己的限制（${ANYTHING}），对这个账号的所有 Codex 对话都有效。`,
});

export function ran(command: string, output: string): CodexCall {
  return {
    name: 'Bash',
    category: 'command',
    target: command,
    input: { command },
    output,
    detail: {
      kind: 'bash',
      stdout: output,
      stderr: '',
      isInterrupted: false,
      note: '',
      cutChars: 0,
    },
  };
}

/** One that fails says its code before what it wrote, and has nothing more to show. */
function failed(command: string, output: string): CodexCall {
  const { detail: _none, ...call } = ran(command, `Exit code 1\n${output}`);
  return { ...call, isFailed: true };
}

export const askedTest: CodexCall = {
  ...ran(TEST, TESTED),
  asks: {
    detail: TEST,
    lines: [reason('跑一次測試，確認改好了。'), ruleOf('npm test')],
    rule: 'npm test',
  },
};

/** Codex's own limits stopped it once: it asks to go without them. */
export const askedAgain: CodexCall = {
  ...ran('git commit -m "Refresh earlier"', '[main 4f1c2ab] Refresh earlier\n'),
  asks: {
    detail: 'git commit -m "Refresh earlier"',
    lines: [
      {
        code: 'codex_card_outside_sandbox',
        text: `这条命令被 Codex 自己的限制挡住了，没有跑成。这次会不受限制地再跑一次：${ANYTHING}。`,
      },
      ruleOf('git commit'),
    ],
    rule: 'git commit',
  },
};

export function edited(folder: string): CodexCall {
  const path = `${folder}/src/auth.rs`;
  const lines = [
    '     let token = load()?;',
    `-    ${OLD_LINE}`,
    `+    ${NEW_LINE}`,
    '         refresh(&token)?;',
  ];
  return {
    name: 'Edit',
    category: 'edit',
    target: 'auth.rs',
    input: { file_path: path, old_string: OLD_LINE, new_string: NEW_LINE },
    output: '',
    detail: {
      kind: 'patch',
      path,
      hunks: [{ oldStart: 41, oldLines: 3, newStart: 41, newLines: 3, lines }],
      isNewFile: false,
      cutLines: 0,
    },
    fileChange: { path, added: 1, removed: 1, isCreated: false },
    asks: { detail: [path, '@@ -41,3 +41,3 @@', ...lines].join('\n') },
  };
}

/** Several files in one change: one new, one gone, one moved. */
export function editedMany(folder: string): CodexCall {
  const file = (name: string) => ({ name, path: `${folder}/src/${name}` });
  const [added, gone, old] = [file('clock.rs'), file('legacy.rs'), file('auth.rs')] as const;
  const to = `${folder}/src/session/auth.rs`;
  const names = [added.name, gone.name, old.name];
  const target = names.join('、');
  const placed: SaidLine[] = [
    { code: 'codex_card_files', params: { files: names, count: 3 }, text: target, in: 'subject' },
    {
      code: 'codex_card_file_added',
      params: { path: added.path },
      text: `${added.path}\n（新文件）`,
      in: 'detail',
    },
    {
      code: 'codex_card_file_deleted',
      params: { path: gone.path },
      text: `${gone.path}\n（删除这个文件）`,
      in: 'detail',
    },
    {
      code: 'codex_card_file_moved',
      params: { path: old.path, to },
      text: `${old.path}\n（移到 ${to}）`,
      in: 'detail',
    },
  ];
  const [, first, second, third] = placed.map(({ text }) => text);
  return {
    name: 'Edit',
    category: 'edit',
    target,
    input: {},
    output: '',
    asks: {
      detail: [
        target,
        `${first}\n+pub fn now() -> u64 {\n+    0\n+}`,
        `${second}\n-pub fn old() {}`,
        third,
      ].join('\n\n'),
      lines: [
        {
          code: 'codex_card_deletes',
          params: { files: [gone.name], count: 1 },
          text: `会删除 ${gone.name}。`,
        },
        {
          code: 'codex_card_moves',
          params: { files: [`${old.name} → ${to}`], count: 1 },
          text: `会移动或改名：${old.name} → ${to}。`,
        },
        ...placed,
      ],
    },
  };
}

function written(folder: string): CodexCall {
  const path = `${folder}/tests/refresh.test.ts`;
  const lines = [
    "it('refreshes before the token ends', () => {",
    '  expect(at(59)).toBe(1);',
    '});',
  ];
  return {
    name: 'Write',
    category: 'create',
    target: 'refresh.test.ts',
    input: { file_path: path, content: `${lines.join('\n')}\n` },
    output: '',
    detail: {
      kind: 'patch',
      path,
      hunks: [
        {
          oldStart: 0,
          oldLines: 0,
          newStart: 1,
          newLines: 3,
          lines: lines.map((one) => `+${one}`),
        },
      ],
      isNewFile: true,
      cutLines: 0,
    },
    fileChange: { path, added: 3, removed: 0, isCreated: true },
  };
}

const ISSUE: CodexCall = {
  name: 'mcp__github__get_issue',
  category: 'other',
  target: 'get_issue',
  input: { owner: 'example', repo: 'app', issue_number: 128 },
  output: '#128 登入後過一陣子就被登出',
};

/** What needs no asking, one after the other. */
export function toolCalls(folder: string): CodexCall[] {
  return [
    ISSUE,
    ran('rg -n is_expired src', 'src/auth.rs:42:    if token.is_expired() {\n'),
    failed(TEST, 'Tests  1 failed | 13 passed (14)'),
    edited(folder),
    written(folder),
    ran(TEST, TESTED),
  ];
}

/** Only a command can be remembered as a rule, which its account keeps. */
export function cardOf({ name, target, asks }: CodexCall): Card {
  const said = asks?.lines?.filter((line) => line.in === undefined).map(({ text }) => text) ?? [];
  return {
    ask: {
      kind: 'permission',
      tool: name,
      subject: target,
      ...(said.length > 0 ? { description: said.join('\n') } : {}),
      options: asks?.rule ? [{ index: 0, kind: 'rule', scope: 'user', subjects: [asks.rule] }] : [],
      ...(asks ? { detail: asks.detail } : {}),
    },
    state: { state: 'pending' },
  };
}

/** What the desktop draws the card from; nothing but its detail where a change has many files. */
export function waitingCard(card: string, call: CodexCall, cwd: string): WaitingCard {
  const { ask } = cardOf(call);
  const description = ask.kind === 'permission' ? ask.description : undefined;
  const said = description ? { cwd, description } : {};
  const isDrawn = Object.keys(call.input).length > 0;
  const words = call.asks?.lines;
  return {
    card,
    ...(isDrawn ? { input: { ...call.input, ...said } } : {}),
    canRemember: true,
    ...(words ? { words } : {}),
  };
}

/** The frame's `cards`: what each was given, then what is said on each, by an entry of its own. */
export function cardEntries(cards: readonly WaitingCard[]): DesktopCardInput[] {
  return [
    ...cards.map(({ words: _words, ...card }) => card),
    ...cards.flatMap(({ card, words }) =>
      words ? [{ card: `${card}/words`, input: words, canRemember: false }] : [],
    ),
  ];
}

/** A question's card, and what the daemon says on it. */
export interface AskedCard {
  card: Card;
  words?: SaidLine[];
}

/** A question one of its subagents asks, which the daemon says ahead of it. */
export function askedBySubagent(name: string): AskedCard {
  const asks = { code: 'codex_card_asks', params: { agent: name }, text: `子代理「${name}」问：` };
  const question = {
    text: `${asks.text}token 快到期時要怎麼處理？`,
    header: 'token',
    options: [
      { label: '到期前更新', description: '到期前 60 秒先換一個新的' },
      { label: '到期後再登入', description: '照現在的做法，到期就登出' },
    ],
    isMulti: false,
  };
  return {
    card: { ask: { kind: 'question', questions: [question] }, state: { state: 'pending' } },
    words: [asks],
  };
}

/** A question whose answer is a secret. */
export function askedForSecret(): AskedCard {
  const question = {
    text: '測試用的資料庫要密碼才連得上，密碼是什麼？',
    header: '密碼',
    options: [
      { label: '先跳過', description: '不跑要連資料庫的測試' },
      { label: '晚點再給', description: '先做別的，做完再問一次' },
    ],
    isMulti: false,
    isSecret: true,
  };
  return {
    card: { ask: { kind: 'question', questions: [question] }, state: { state: 'pending' } },
  };
}

/** What of `given` stays in the conversation: a secret is for Codex alone. */
export function keptAnswer(ask: CardAsk, given: CardAnswer): CardAnswer {
  if (ask.kind !== 'question' || given.kind !== 'question') return given;
  const answers = given.answers.map((answer, at) =>
    ask.questions[at]?.isSecret ? { labels: [] } : answer,
  );
  return { ...given, answers };
}

/** A card the person answered with `given`, in the window `viewer`. */
export function answeredState(given: CardAnswer, at: string, viewer?: string): CardState {
  return {
    state: 'answered',
    answer: given,
    by: 'desktop',
    at,
    ...(viewer ? { viewer: { id: viewer } } : {}),
  };
}

/** Whether `given` answers the card: it may name only an option that is there. */
export function fitsCodexCard(ask: CardAsk, given: CardAnswer): boolean {
  if (ask.kind === 'question') return given.kind === 'question';
  if (ask.kind !== 'permission' || given.kind !== 'permission') return false;
  if (given.option === undefined) return true;
  return given.decision === 'allow' && ask.options.some(({ index }) => index === given.option);
}
