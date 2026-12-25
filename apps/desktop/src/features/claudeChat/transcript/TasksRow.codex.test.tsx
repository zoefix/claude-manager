// A subagent of Codex's that the tasks panel does not list, as those of an old page: its line opens
// in place to what it was told and what it did, which is read once somebody looks.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DesktopTask, ItemBody, ToolCall } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import type { ErrorCode, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import type { ToolItem } from '../chatModel';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { chatRef } from '../viewer/fixtures/daemonLog';
import { TasksRow } from './TasksRow';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const TOLD = 'Find what renews the token\n\nOnly look, change nothing.';
const LINE = /^子代理：Find what renews the token/;
const READING = '正在讀它做了什麼…';
const at = (seconds: number) => new Date(Date.UTC(2026, 11, 20, 8, 0, seconds)).toISOString();

const agent = (id: string, input: unknown, over: Partial<ToolCall> = {}): ItemBody => ({
  kind: 'tool',
  call: id,
  name: 'Agent',
  category: 'agent',
  group: id,
  target: '',
  state: 'done',
  isBlocked: false,
  input,
  output: '',
  ...over,
});
const told = { description: 'Find what renews the token', prompt: TOLD };

const step = (id: string, input: unknown, over = {}): DesktopTask['steps'][number] => ({
  id,
  tool: 'Bash',
  input,
  state: 'done',
  output: '',
  startedAt: at(1),
  endedAt: at(1),
  isBlocked: false,
  ...over,
});

const taskOf = (id: string, over: Partial<DesktopTask> = {}): DesktopTask => ({
  id,
  kind: 'agent',
  title: 'Find what renews the token',
  detail: '',
  command: '',
  state: 'done',
  isBackground: true,
  startedAt: at(0),
  endedAt: at(90),
  cliId: `thread-${id}`,
  steps: [
    step('s1', { command: 'npm test' }),
    { ...step('s2', { description: 'tests' }), tool: 'Agent' },
    step('s3', { command: 'npm publish' }, { state: 'stopped', isRefused: true }),
  ],
  stepCount: 3,
  summary: '',
  result: 'In **two** places.',
  isHandedBack: false,
  model: 'gpt-lab-mini',
  effort: 'low',
  ...over,
});

/** What the daemon answers each time it is asked, held until the test lets it go. */
function answering(tab: AgentTab) {
  const held: ((give: () => unknown) => void)[] = [];
  tab.fake.answer('chat.ask', () =>
    new Promise<() => unknown>((resolve) => held.push(resolve)).then((give) => give()),
  );
  const give = async (answer: () => unknown) => {
    await waitFor(() => expect(held).toHaveLength(1));
    await act(async () => held.shift()?.(answer));
  };
  return {
    gives: (task: DesktopTask | null) => give(() => ({ replies: [{ type: 'subagent', task }] })),
    refuses: (code: ErrorCode) =>
      give(() => {
        throw new DaemonError({ code, message: '' });
      }),
  };
}

const asked = (tab: AgentTab) =>
  tab.fake
    .sent('chat.ask')
    .map((params) => (params as { question: { type: string; item?: string } }).question)
    .filter(({ type }) => type === 'read_subagent')
    .map(({ item }) => item);

/** The row of `calls`, as a tab with `provider` has them. */
async function row(provider: Provider, calls: Record<string, ItemBody>) {
  const tab = await openAgentTab(provider);
  tab.says((log) => {
    for (const [id, body] of Object.entries(calls)) log.add(id, body);
  });
  const daemon = answering(tab);
  const tools = () => tab.chat().items.filter((item): item is ToolItem => item.kind === 'tool');
  const { user } = renderWithProviders(<TasksRow tabId={tab.id} tools={tools()} />);
  return { tab, daemon, user };
}

afterEach(closeAgentTabs);

describe('a subagent of Codex of an earlier turn', () => {
  it('opens in the conversation to what it was told, and to what it did once that is read', async () => {
    const tab = await openAgentTab('codex');
    const daemon = answering(tab);
    tab.says((log) => {
      log.add('u1', { kind: 'user', text: 'Look around', images: [], fromQueue: false });
      log.add('c1', agent('c1', told));
      log.add('a1', { kind: 'assistant', text: 'Two places.', isStreaming: false });
    });
    const { user } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
    const line = await screen.findByRole('button', { name: LINE });
    expect(line).toHaveAttribute('aria-expanded', 'false');
    expect(asked(tab)).toEqual([]);

    await user.click(line);
    expect(line).toHaveAttribute('aria-expanded', 'true');
    const shown = within(document.querySelector('[data-item-id="c1"]') as HTMLElement);
    expect(shown.getByRole('status')).toHaveTextContent(READING);
    expect(shown.getByText('交辦內容')).toBeInTheDocument();
    expect(shown.getByText(/Only look, change nothing/)).toBeInTheDocument();
    await waitFor(() => expect(asked(tab)).toEqual(['c1']));
    expect(tab.fake.sent('chat.ask').at(-1)).toMatchObject({ chat: chatRef() });

    await daemon.gives(taskOf('c1'));
    expect(shown.queryByText(READING)).toBeNull();
    expect(shown.getByText('two')).toBeInTheDocument();
    expect(shown.getByRole('button', { name: /npm test/ })).toBeInTheDocument();
    // One of its own, which goes by a name alone.
    expect(shown.getByRole('button', { name: /^子代理：tests/ })).toBeInTheDocument();
    expect(shown.getByRole('button', { name: /^沒有執行 npm publish/ })).toBeInTheDocument();
    expect(shown.getAllByRole('definition').map((each) => each.textContent)).toEqual([
      'GPT Lab mini',
      'Low',
    ]);
    expect(line).toHaveTextContent('1m 30s');
    expect(shown.queryByRole('button', { name: /停止/ })).toBeNull();
    // Told once, and what it is only by its line.
    expect(shown.getAllByText('交辦內容')).toHaveLength(1);
    expect(shown.queryByText('子代理 · 在背景執行')).toBeNull();

    await user.click(line);
    expect(shown.queryByText('交辦內容')).toBeNull();
    await user.click(line);
    expect(shown.getByText('two')).toBeInTheDocument();
    expect(asked(tab)).toEqual(['c1']);
  });

  it('goes by its name where nobody tells what it was asked', async () => {
    const { user, daemon } = await row('codex', { c1: agent('c1', { description: 'tests' }) });
    const line = await screen.findByRole('button', { name: /^子代理：tests/ });
    await user.click(line);
    expect(screen.queryByText('交辦內容')).toBeNull();
    await daemon.gives(taskOf('c1', { steps: [], result: '', state: 'failed' }));
    expect(line).toHaveTextContent('失敗');
    expect(screen.getByText('沒有其他內容。')).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent('CLI');
  });

  it.each<[ErrorCode, string]>([
    ['instance_not_running', '帳號開著時才看得到。啟動帳號後再試一次。'],
    ['internal', '暫時讀不出來。'],
  ])('says so when it cannot be read just now (%s), and tries again', async (code, words) => {
    const { tab, user, daemon } = await row('codex', { c1: agent('c1', told) });
    const line = await screen.findByRole('button', { name: LINE });
    await user.click(line);
    expect(screen.queryByRole('button', { name: '再試' })).toBeNull();
    await daemon.refuses(code);
    expect(screen.getByRole('status')).toHaveTextContent(words);
    expect(screen.getByText(/Only look, change nothing/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '再試' }));
    expect(screen.getByRole('status')).toHaveTextContent(READING);
    await waitFor(() => expect(asked(tab)).toEqual(['c1', 'c1']));
    await daemon.gives(taskOf('c1'));
    expect(screen.getByText('two')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '再試' })).toBeNull();
    // What was pressed is gone: whoever is at the keyboard goes on from the line.
    expect(line).toHaveFocus();
  });

  it('says so when nothing is left of it, and offers no other try', async () => {
    const { user, daemon } = await row('codex', { c1: agent('c1', told) });
    await user.click(await screen.findByRole('button', { name: LINE }));
    await daemon.refuses('codex_conversation_missing');
    expect(screen.getByRole('status')).toHaveTextContent('它做過什麼，這裡已經查不到了。');
    expect(screen.queryByRole('button', { name: '再試' })).toBeNull();
  });

  it('that never started says why, and has nothing to be read', async () => {
    const output = 'agent thread limit reached (max 6)';
    const { tab, user } = await row('codex', { c1: agent('c1', told, { state: 'error', output }) });
    const line = await screen.findByRole('button', { name: /Find what renews the token/ });
    expect(line).not.toHaveAccessibleName(LINE);
    if (line.getAttribute('aria-expanded') !== 'true') await user.click(line);
    expect(await screen.findByRole('alert')).toHaveTextContent(output);
    expect(asked(tab)).toEqual([]);
  });

  it('stands beside one that the panel lists, which leads there', async () => {
    const tab = await openAgentTab('codex');
    tab.says((log) => {
      log.add('c1', agent('c1', told));
      log.add('c2', agent('c2', { description: 'release notes' }));
    });
    tab.shows({ tasks: [taskOf('c2', { title: 'release notes', state: 'running' })] });
    const tools = tab.chat().items.filter((item): item is ToolItem => item.kind === 'tool');
    renderWithProviders(<TasksRow tabId={tab.id} tools={tools} />);
    expect(await screen.findByRole('button', { name: LINE })).toHaveAttribute('aria-expanded');
    const listed = screen.getByRole('button', { name: /子代理：release notes/ });
    expect(listed).not.toHaveAttribute('aria-expanded');
    expect(listed).toHaveAccessibleName(/在背景任務面板中查看$/);
  });
});

describe('a subagent of Claude of an earlier turn', () => {
  it('says what its call does, as before', async () => {
    const { tab, user } = await row('claude', { c1: agent('c1', told) });
    const line = await screen.findByRole('button', { name: /Find what renews the token/ });
    expect(line).not.toHaveAccessibleName(LINE);
    await user.click(line);
    expect(screen.queryByRole('status')).toBeNull();
    expect(asked(tab)).toEqual([]);
  });
});
