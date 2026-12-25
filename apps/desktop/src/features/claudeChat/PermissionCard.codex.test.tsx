// The cards of a conversation with Codex: what the daemon says on them in the person's language,
// and what "always" means there. Claude's, held against them, read as they always did.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CardAsk, DesktopCardInput } from '@/gen/proto';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from './chatStore';
import { RequestCard, type RequestItem, SettledRequest } from './PermissionCard';
import { type AgentTab, closeAgentTabs, openAgentTab } from './viewer/agentTabKit';
import { iso, START_MS } from './viewer/fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const CARD = 'card-1';
const REASON = {
  code: 'codex_card_reason',
  params: { reason: 'To check it' },
  text: 'Codex 说：「To check it」',
};
const RULE = {
  code: 'codex_card_rule_prefix',
  params: { command: 'npm test' },
  text: '如果选「始终允许」：……',
};
const COMMAND: CardAsk = {
  kind: 'permission',
  tool: 'Bash',
  subject: 'npm test -- --run',
  description: `${REASON.text}\n${RULE.text}`,
  options: [{ index: 0, kind: 'rule', scope: 'user', subjects: ['npm test'] }],
  detail: 'npm test -- --run\n\ncwd: /work',
};

function requestOf(tab: AgentTab): RequestItem | undefined {
  return tab.chat().items.find((item): item is RequestItem => item.kind === 'request');
}

function Cards({ tab }: { tab: AgentTab }) {
  const item = useChatStore((state) =>
    state.chats[tab.id]?.items.find((one): one is RequestItem => one.kind === 'request'),
  );
  if (!item) return null;
  return item.state === 'pending' ? (
    <RequestCard tabId={tab.id} item={item} position={1} total={1} onLink={vi.fn()} />
  ) : (
    <SettledRequest item={item} />
  );
}

/** A card waits in a tab with `provider`; `words` are what the frame says on it by codes. */
async function waits(
  provider: Provider,
  ask: CardAsk,
  {
    input,
    words,
    opened,
  }: { input?: unknown; words?: readonly unknown[]; opened?: (tab: AgentTab) => void } = {},
) {
  const tab = await openAgentTab(provider);
  opened?.(tab);
  tab.says((log) => log.add(CARD, { kind: 'card', ask, state: { state: 'pending' } }));
  const cards: DesktopCardInput[] = [
    { card: CARD, canRemember: true, ...(input === undefined ? {} : { input }) },
    ...(words ? [{ card: `${CARD}/words`, input: words, canRemember: false }] : []),
  ];
  tab.shows({ cards });
  const { user } = renderWithProviders(<Cards tab={tab} />);
  const card = await screen.findByRole('region');
  return { tab, user, card };
}

const answers = (tab: AgentTab) => tab.sent().map(({ answer }) => answer);
const lines = (card: HTMLElement) =>
  [...card.querySelectorAll('p')].map(({ textContent }) => textContent);

afterEach(closeAgentTabs);

describe('a command Codex asks about', () => {
  const input = { command: 'npm test -- --run', cwd: '/work', description: COMMAND.description };

  it('is told in the person’s language, with what an always means beside its button', async () => {
    const { tab, user, card } = await waits('codex', COMMAND, { input, words: [REASON, RULE] });
    expect(within(card).getByRole('heading')).toHaveTextContent('允許 Bash：npm test -- --run？');
    expect(lines(card)).toEqual([
      'Codex 說：「To check it」',
      expect.stringMatching(/^如果選「之後都允許」：以後開頭是「npm test」的指令都不再詢問/),
    ]);
    const box = within(card).getByRole('group', { name: '完整內容' });
    expect(box.textContent).toBe('npm test -- --run\n\ncwd: /work');

    const always = within(card).getByRole('button', { name: '之後都允許 npm test' });
    // A first move of the mouse, which a hover alone does not count as.
    await user.pointer({ target: document.body });
    await user.hover(always);
    const tip = await screen.findByRole('tooltip');
    expect(tip).toHaveTextContent('對這個帳號的所有 Codex 對話都有效');
    expect(document.body).not.toHaveTextContent(/\.claude|專案|所有動作/);
    await user.click(always);
    expect(answers(tab)).toEqual([{ kind: 'permission', decision: 'allow', option: 0 }]);

    tab.says((log) =>
      log.change(CARD, (body) => ({
        ...body,
        kind: 'card',
        ask: COMMAND,
        state: {
          state: 'answered',
          answer: { kind: 'permission', decision: 'allow', option: 0 },
          by: 'desktop',
          at: iso(START_MS),
        },
      })),
    );
    tab.shows({ cards: [] });
    expect(await screen.findByText('已允許：之後都允許 npm test')).toBeVisible();
  });

  it('keeps the note on an always away while a refusal is written', async () => {
    const { user, card } = await waits('codex', COMMAND, { input, words: [REASON, RULE] });
    await user.click(within(card).getByRole('button', { name: '拒絕並說明' }));
    expect(lines(card)).toEqual(['Codex 說：「To check it」']);
  });

  it('is told in the daemon’s words where it gives no codes, or ones that cannot be read', async () => {
    const plain = await waits('codex', COMMAND, { input });
    expect(lines(plain.card)).toEqual([COMMAND.description]);
    closeAgentTabs();
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull());
    const broken = await waits('codex', COMMAND, { input, words: [REASON, { code: 'x' }] });
    expect(lines(broken.card)).toEqual([COMMAND.description]);
  });

  it('says once what stands at the start of an input that was cut', async () => {
    const { card } = await waits(
      'codex',
      { ...COMMAND, detailTotal: 90_000 },
      {
        input: { truncated: `${COMMAND.description}\n\nnpm test -- --run\nmore` },
        words: [REASON, RULE],
      },
    );
    const box = within(card).getByRole('group', { name: '完整內容' });
    expect(box.textContent).toBe('npm test -- --run\nmore');
    expect(card).toHaveTextContent('內容過長，這裡只顯示開頭');
    expect(within(card).getAllByText(/To check it/)).toHaveLength(1);
  });

  it('stands out where its own limits stopped it once', async () => {
    const again = { code: 'codex_card_outside_sandbox', text: '……' };
    const { card } = await waits('codex', COMMAND, { input, words: [REASON, again, RULE] });
    expect(within(card).getByText(/^這條指令被 Codex 自己的限制擋住了/)).toHaveAttribute(
      'data-telling',
    );
    expect(within(card).getByText('Codex 說：「To check it」')).not.toHaveAttribute('data-telling');
  });
});

describe('a folder a yes would open, on Windows', () => {
  const GUEST = '/mnt/cm-host/c/Users/me/app';
  const HOST = 'C:\\Users\\me\\app';
  /** The agent has said where it is: from then on the conversation's folder is as Linux names it. */
  const saidWhere = (tab: AgentTab) =>
    act(() =>
      useChatStore
        .getState()
        .changeViewer(tab.id, (state) => ({ ...state, viewer: { ...state.viewer, cwd: GUEST } })),
    );

  beforeEach(() => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0');
  });
  afterEach(() => void vi.restoreAllMocks());

  it('is named as Windows names it on Codex’s card', async () => {
    const opens = {
      code: 'codex_card_opens_folder',
      params: { folder: GUEST },
      text: `允许之后，它在这次对话里还能直接改「${GUEST}」里的任何文件。`,
    };
    const ask: CardAsk = {
      kind: 'permission',
      tool: 'Edit',
      subject: 'a.txt',
      description: opens.text,
      options: [],
      detail: 'a.txt',
    };
    const { card } = await waits('codex', ask, { words: [opens], opened: saidWhere });
    expect(card).toHaveTextContent(`還能直接修改「${HOST}」裡的任何檔案`);
    expect(card).not.toHaveTextContent(GUEST);
  });

  it('is on Claude’s too, before and after the answer, which says only which option', async () => {
    const ask: CardAsk = {
      kind: 'permission',
      tool: 'Bash',
      subject: 'ls',
      description: '',
      options: [{ index: 0, kind: 'directory', scope: 'session', subjects: [GUEST] }],
      detail: 'ls',
    };
    const { tab, user, card } = await waits('claude', ask, {
      input: { command: 'ls' },
      opened: saidWhere,
    });
    const label = `允許，並讓 Claude 存取 ${HOST}`;
    await user.click(within(card).getByRole('button', { name: label }));
    const answer = { kind: 'permission', decision: 'allow', option: 0 } as const;
    expect(answers(tab)).toEqual([answer]);
    const state = { state: 'answered', answer, by: 'desktop', at: iso(START_MS) } as const;
    tab.says((log) => log.change(CARD, (body) => ({ ...body, kind: 'card', ask, state })));
    tab.shows({ cards: [] });
    expect(await screen.findByText(`已允許：${label}`)).toBeVisible();
  });
});

it('names every file of a change in the person’s language', async () => {
  const [added, gone] = ['/work/new.txt\n（新文件）', '/work/old.txt\n（删除这个文件）'];
  const ask: CardAsk = {
    kind: 'permission',
    tool: 'Edit',
    subject: 'new.txt、old.txt',
    description: '会删除 old.txt。',
    options: [],
    detail: `new.txt、old.txt\n\n${added}\n+one\n\n${gone}\n-two`,
  };
  const { card } = await waits('codex', ask, {
    words: [
      {
        code: 'codex_card_deletes',
        params: { files: ['old.txt'], count: 1 },
        text: '会删除 old.txt。',
      },
      {
        code: 'codex_card_files',
        params: { files: ['new.txt', 'old.txt'], count: 2 },
        text: 'new.txt、old.txt',
        in: 'subject',
      },
      {
        code: 'codex_card_file_added',
        params: { path: '/work/new.txt' },
        text: added,
        in: 'detail',
      },
      {
        code: 'codex_card_file_deleted',
        params: { path: '/work/old.txt' },
        text: gone,
        in: 'detail',
      },
    ],
  });
  expect(within(card).getByRole('heading')).toHaveTextContent('允許 Edit：new.txt、old.txt？');
  expect(lines(card)).toEqual(['會刪除 old.txt。']);
  expect(within(card).getByRole('group', { name: '完整內容' }).textContent).toBe(
    'new.txt、old.txt\n\n/work/new.txt\n（新檔案）\n+one\n\n/work/old.txt\n（刪除這個檔案）\n-two',
  );
});

it('says what a tool does in its own words, and that every use of it would be allowed', async () => {
  const tool = 'mcp__notes__save';
  const ask: CardAsk = {
    kind: 'permission',
    tool,
    subject: '',
    description: 'Saves one note.',
    options: [{ index: 0, kind: 'rule', scope: 'user', subjects: [tool] }],
    detail: 'text: x',
  };
  const words = [{ text: 'Saves one note.' }];
  const { card } = await waits('codex', ask, { input: { text: 'x' }, words });
  expect(within(card).getByText('Saves one note.')).toBeVisible();
  expect(within(card).getByRole('button', { name: '之後都允許 notes · save' })).toBeEnabled();
  expect(card).toHaveTextContent('以後使用這個工具都不再詢問，對這個帳號的所有 Codex 對話都有效');
});

describe('a question a subagent asks', () => {
  const asks = { code: 'codex_card_asks', params: { agent: 'Ada' }, text: '子代理「Ada」问：' };
  const asked = (text: string): CardAsk => ({
    kind: 'question',
    questions: [{ text, options: [{ label: 'Red' }, { label: 'Blue' }], isMulti: false }],
  });
  /** Answered, and no frame says anything on it any more. */
  const isAnswered = (tab: AgentTab, ask: CardAsk) => {
    tab.says((log) =>
      log.change(CARD, (body) => ({
        ...body,
        kind: 'card',
        ask,
        state: {
          state: 'answered',
          answer: { kind: 'question', answers: [{ labels: ['Red'] }] },
          by: 'desktop',
          at: iso(START_MS),
        },
      })),
    );
    tab.shows({ cards: [] });
  };

  it('says which one asks it, and the answer goes back as it came', async () => {
    const ask = asked(`${asks.text}Which colour?`);
    const { tab, user, card } = await waits('codex', ask, { words: [asks] });
    expect(card).toHaveTextContent('子代理「Ada」問：Which colour?');
    await user.click(within(card).getByRole('radio', { name: 'Red' }));
    await user.click(within(card).getByRole('button', { name: /^送出/ }));
    expect(answers(tab)).toEqual([{ kind: 'question', answers: [{ labels: ['Red'] }] }]);
    expect(requestOf(tab)?.state).toBe('allowed');
  });

  it.each([
    ['one with a name', '子代理「Ada」问：Which colour?', '子代理「Ada」問：Which colour? Red'],
    ['one without', '子代理问：Which colour?', '子代理問：Which colour? Red'],
    ['none at all', 'Which colour?', 'Which colour? Red'],
  ])('still says so once it is answered, without its code: %s', async (_, text, left) => {
    const { tab } = await waits('codex', asked(text));
    isAnswered(tab, asked(text));
    expect((await screen.findByText('Red')).parentElement).toHaveTextContent(left);
    expect(document.body).not.toHaveTextContent('问');
  });

  it('is left as it was asked in a conversation with Claude', async () => {
    const text = '子代理问：Which colour?';
    const { tab, card } = await waits('claude', asked(text));
    expect(card).toHaveTextContent(text);
    isAnswered(tab, asked(text));
    expect((await screen.findByText('Red')).parentElement).toHaveTextContent(`${text} Red`);
  });
});

it('leaves Claude’s cards as they are', async () => {
  const ask: CardAsk = {
    kind: 'permission',
    tool: 'Bash',
    subject: 'npm test',
    description: 'Run the tests',
    options: [{ index: 0, kind: 'rule', scope: 'user', subjects: ['Bash(npm test)'] }],
    detail: 'npm test',
  };
  const input = { command: 'npm test', description: 'Run the tests' };
  const { user, card } = await waits('claude', ask, { input });
  expect(lines(card)).toEqual(['Run the tests']);
  await user.hover(within(card).getByRole('button', { name: '所有專案都允許 Bash(npm test)' }));
  expect(await screen.findByRole('tooltip')).toHaveTextContent('會寫入 ~/.claude/settings.json');
});
