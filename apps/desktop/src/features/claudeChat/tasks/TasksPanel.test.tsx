import { act, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { INITIAL_CHAT } from '../chatModel';
import { send } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { createDaemonChat } from '../viewer/daemonState';
import { daemonChatOf, putDaemonChat } from '../viewer/daemonStore';
import { chatRef, iso } from '../viewer/fixtures/daemonLog';
import { DESKTOP } from '../viewer/fixtures/desktopFrame';
import { TaskLine } from './TaskLine';
import { TasksPanel } from './TasksPanel';
import type { BackgroundTask } from './taskModel';
import { clearFinishedTasks } from './tasksActions';
import { useTasksPanelStore } from './tasksPanelStore';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));
vi.mock('./taskStop', async (original) => ({
  ...(await original<typeof import('./taskStop')>()),
  stopTask: vi.fn(async () => ({ status: 'done' })),
  openTasksInTerminal: vi.fn(async () => {}),
}));
const TAB = 'tab';

function task(id: string, over: Partial<BackgroundTask> = {}): BackgroundTask {
  return {
    id,
    kind: 'agent',
    title: `任務 ${id}`,
    detail: '',
    command: '',
    state: 'done',
    isBackground: true,
    startedAt: 1000,
    endedAt: 13_000,
    cliId: id,
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
    ...over,
  };
}

function seed(tasks: readonly BackgroundTask[]) {
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', tasks } } });
}

/** The tasks as the daemon tells them, again with every frame. */
function tell(tasks: readonly BackgroundTask[]) {
  const told = tasks.map(({ isCleared: _here, startedAt, endedAt, ...task }) => ({
    ...task,
    ...(startedAt === null ? {} : { startedAt: iso(startedAt) }),
    ...(endedAt === null ? {} : { endedAt: iso(endedAt) }),
  }));
  const state = daemonChatOf(TAB) ?? createDaemonChat(chatRef());
  const desktop = { ...DESKTOP, tasks: told } as never;
  putDaemonChat(TAB, { ...state, viewer: { ...state.viewer, desktop } });
}

function openPanel(over = {}) {
  useTasksPanelStore.setState({
    tabs: {
      [TAB]: {
        isOpen: true,
        isWide: false,
        isFinishedOpen: true,
        expanded: [],
        focus: null,
        ...over,
      },
    },
  });
}

beforeEach(() => {
  vi.mocked(send).mockClear();
  useTasksPanelStore.setState({ tabs: {} });
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('TasksPanel', () => {
  it('puts what is running on top and counts each kind', async () => {
    seed([
      task('a'),
      task('b', { state: 'running', endedAt: null }),
      task('c', { state: 'failed' }),
    ]);
    openPanel();
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    const headings = await screen.findAllByRole('heading', { level: 4 });
    expect(headings.map((heading) => heading.textContent)).toEqual(['進行中1', '已完成2']);
    const rows = screen.getAllByRole('listitem');
    expect(rows[0]).toHaveTextContent('任務 b');
    expect(screen.getByText('失敗')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('12s')).toBeInTheDocument();
  });

  it('says so when there is nothing, with nothing to clear', async () => {
    seed([]);
    openPanel();
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    expect(await screen.findByText('目前沒有背景任務')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '清除已完成' })).toBeDisabled();
  });

  it('folds what has finished', async () => {
    seed([task('a')]);
    openPanel();
    const { user } = renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    const toggle = await screen.findByRole('button', { name: /^已完成/ });
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('listitem')).not.toBeInTheDocument();
  });

  it('shows ten rows at a time', async () => {
    seed(Array.from({ length: 23 }, (_, index) => task(String(index))));
    openPanel();
    const { user } = renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    expect(await screen.findAllByRole('listitem')).toHaveLength(10);
    await user.click(screen.getByRole('button', { name: '顯示更多' }));
    expect(screen.getAllByRole('listitem')).toHaveLength(20);
    await user.click(screen.getByRole('button', { name: '顯示更多' }));
    expect(screen.getAllByRole('listitem')).toHaveLength(23);
    expect(screen.queryByRole('button', { name: '顯示更多' })).not.toBeInTheDocument();
  });

  it('brings a task asked for into view by scrolling its own list, never what is around it', async () => {
    const scroll = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {});
    seed([task('a')]);
    openPanel({ focus: { id: 'a', serial: 1 } });
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    expect(await screen.findByRole('button', { name: /任務 a/ })).toHaveFocus();
    expect(scroll).not.toHaveBeenCalled();
    scroll.mockRestore();
  });

  it('draws a task asked for from the conversation even past the first ten', async () => {
    const tasks = Array.from({ length: 15 }, (_, index) => task(String(index)));
    seed(tasks);
    openPanel({ focus: { id: '0', serial: 1 }, expanded: ['0'] });
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    const row = await screen.findByRole('button', { name: /任務 0/ });
    expect(row).toHaveFocus();
    expect(row).toHaveAttribute('aria-expanded', 'true');
  });

  it('clears what has finished for good, and leaves what runs', async () => {
    const tasks = [task('a'), task('b', { state: 'running', endedAt: null })];
    tell(tasks);
    openPanel();
    const { user } = renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    await user.click(await screen.findByRole('button', { name: '清除已完成' }));
    expect(screen.queryByText('任務 a')).not.toBeInTheDocument();
    expect(screen.getByText('任務 b')).toBeInTheDocument();
    act(() => tell(tasks));
    expect(screen.queryByText('任務 a')).not.toBeInTheDocument();
    expect(screen.getByText('任務 b')).toBeInTheDocument();
  });

  it('closes on Escape and hands focus back', async () => {
    seed([task('a')]);
    openPanel();
    const onClosed = vi.fn();
    const { user } = renderWithProviders(<TasksPanel tabId={TAB} onClosed={onClosed} />);
    await screen.findByRole('heading', { level: 3 });
    await user.click(screen.getByRole('button', { name: /任務 a/ }));
    await user.keyboard('{Escape}');
    expect(onClosed).toHaveBeenCalled();
    expect(useTasksPanelStore.getState().tabs[TAB]?.isOpen).toBe(false);
  });

  it('opens a subagent to its steps and answer, without the tools that say nothing', async () => {
    seed([
      task('a', {
        detail: 'Explore',
        result: '找到 3 處',
        steps: [
          { id: 's1', tool: 'Grep', input: { pattern: 'token' }, state: 'done', output: '' },
          { id: 's2', tool: 'SubagentHandback', input: {}, state: 'done', output: '' },
        ],
      }),
    ]);
    openPanel({ expanded: ['a'] });
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    expect(await screen.findByText('子代理 · Explore · 在背景執行')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '搜尋了 token' })).toBeInTheDocument();
    expect(screen.queryByText(/SubagentHandback/)).not.toBeInTheDocument();
    expect(screen.getByText('找到 3 處')).toBeInTheDocument();
  });

  it('opens a command to the command, how it ended and what it wrote', async () => {
    seed([
      task('a', {
        kind: 'shell',
        command: 'grep -r x',
        summary: 'Background command "x" completed (exit code 1: No matches found)',
        result: 'nothing',
      }),
    ]);
    openPanel({ expanded: ['a'] });
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    expect(await screen.findByText('grep -r x')).toBeInTheDocument();
    expect(screen.getByText('結束代碼 1：No matches found')).toBeInTheDocument();
    expect(screen.getByText('nothing')).toBeInTheDocument();
  });

  it('asks for a running command’s output only while its row is open', async () => {
    const running = task('a', { kind: 'shell', state: 'running', endedAt: null });
    seed([running]);
    openPanel();
    const { user } = renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    // The row's head; its stop button beside it names the task too.
    const row = await screen.findByRole('button', { name: /^進行中任務 a/ });
    expect(send).not.toHaveBeenCalled();
    await user.click(row);
    expect(send).toHaveBeenCalledWith(TAB, { type: 'read_task_output', task: 'a' });
  });

  it('does not ask Codex for it, whose output comes with the task', async () => {
    const { openTab, closeTab } = useTerminalStore.getState();
    const id = openTab(2, 'claude', '/work', { chat: true, provider: 'codex' });
    const said = (result: string) =>
      useChatStore.setState({
        chats: {
          [id]: {
            ...INITIAL_CHAT,
            phase: 'active',
            tasks: [task('a', { kind: 'shell', state: 'running', endedAt: null, result })],
          },
        },
      });
    said('first line');
    const { user } = renderWithProviders(<TasksPanel tabId={id} onClosed={() => {}} />);
    await user.click(await screen.findByRole('button', { name: /^進行中任務 a/ }));
    expect(await screen.findByText('first line')).toBeInTheDocument();
    act(() => said('second line'));
    expect(screen.getByText('second line')).toBeInTheDocument();
    expect(send).not.toHaveBeenCalled();
    closeTab(id);
  });

  it('does not make up details the CLI did not give', async () => {
    seed([task('a', { startedAt: null, endedAt: null })]);
    openPanel({ expanded: ['a'] });
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    expect(await screen.findByText('CLI 沒有提供其他內容。')).toBeInTheDocument();
    expect(screen.queryByText(/\ds$/)).not.toBeInTheDocument();
  });
});

describe('what a subagent runs on', () => {
  const head = (title: string) => screen.findByRole('button', { name: new RegExp(title) });

  it('reads quietly on the task’s row, with the full words on hover and for a screen reader', async () => {
    seed([task('a', { model: 'claude-opus-5-5', effort: 'high' })]);
    openPanel();
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    const row = await head('任務 a');
    expect(row).toHaveAccessibleName(/^任務 a\s*模型：Opus 5\.5，思考強度：High/);
    const shown = within(row).getByText('Opus 5.5 · High');
    expect(shown).toHaveAttribute('aria-hidden', 'true');
    expect(shown.parentElement).toHaveAttribute('title', '模型：Opus 5.5，思考強度：High');
  });

  it('names only the model when no effort was given, and one it has no words for as it is', async () => {
    seed([
      task('a', { model: 'claude-haiku-5-5' }),
      task('b', { model: 'claude-sonnet-5-5', effort: 'turbo' }),
    ]);
    openPanel();
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    expect(await head('任務 a')).toHaveAccessibleName(/模型：Haiku 5\.5(?!，)/);
    expect(within(await head('任務 a')).getByText('Haiku 5.5')).toBeInTheDocument();
    expect(within(await head('任務 b')).getByText('Sonnet 5.5 · Turbo')).toBeInTheDocument();
  });

  it('draws nothing for it until the subagent has said', async () => {
    seed([task('a')]);
    openPanel({ expanded: ['a'] });
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    const row = await head('任務 a');
    expect(row).not.toHaveAccessibleName(/模型/);
    expect(screen.queryByText('模型')).not.toBeInTheDocument();
    expect(screen.queryByRole('term')).not.toBeInTheDocument();
  });

  it('uses the names of this session’s model menu', async () => {
    useChatStore.setState({
      chats: {
        [TAB]: {
          ...INITIAL_CHAT,
          phase: 'active',
          modelChoices: [{ value: 'sonnet', name: 'Sonnet 5.5 (1M)' }],
          tasks: [task('a', { model: 'sonnet', effort: 'xhigh' })],
        },
      },
    });
    openPanel();
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    expect(within(await head('任務 a')).getByText('Sonnet 5.5 (1M) · Extra')).toBeInTheDocument();
  });

  it('spells both out when the task is open, under the menu’s own labels', async () => {
    seed([task('a', { model: 'claude-opus-5-5', effort: 'max', detail: 'Explore' })]);
    openPanel({ expanded: ['a'] });
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    await screen.findByText('子代理 · Explore · 在背景執行');
    const terms = screen.getAllByRole('term').map((term) => term.textContent);
    const values = screen.getAllByRole('definition').map((value) => value.textContent);
    expect(terms).toEqual(['模型', '思考強度']);
    expect(values).toEqual(['Opus 5.5', 'Max']);
    expect(screen.getAllByRole('definition')[0]).toHaveAttribute('title', 'claude-opus-5-5');
  });

  it('leaves the effort out of the open task when there is none', async () => {
    seed([task('a', { model: 'claude-haiku-5-5' })]);
    openPanel({ expanded: ['a'] });
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    await screen.findByText('子代理 · 在背景執行');
    expect(screen.getAllByRole('term').map((term) => term.textContent)).toEqual(['模型']);
  });
});

describe('TaskLine', () => {
  const tool = (id: string) => ({
    kind: 'tool' as const,
    id,
    tool: 'Agent',
    input: {},
    state: 'done' as const,
    output: '',
    isTask: true as const,
  });

  it('reads as one line that opens the panel at that task, even after it was cleared', async () => {
    tell([task('a')]);
    clearFinishedTasks(TAB);
    expect(useChatStore.getState().chats[TAB]?.tasks[0]?.isCleared).toBe(true);
    const { user } = renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a')]} />);
    const line = await screen.findByRole('button', { name: /子代理：任務 a/ });
    expect(line).toHaveTextContent('12s');
    await user.click(line);
    await act(async () => {});
    const panel = useTasksPanelStore.getState().tabs[TAB];
    expect(panel).toMatchObject({ isOpen: true, expanded: ['a'], focus: { id: 'a' } });
    expect(useChatStore.getState().chats[TAB]?.tasks[0]?.isCleared).toBe(false);
  });

  it('sums up tasks started side by side', async () => {
    seed([task('a'), task('b', { state: 'running', endedAt: null })]);
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a'), tool('b')]} />);
    expect(
      await screen.findByRole('button', { name: /2 個背景任務，1 個進行中/ }),
    ).toBeInTheDocument();
  });

  it('names what a single subagent runs on, after what it is doing', async () => {
    seed([task('a', { model: 'claude-opus-5-5', effort: 'high' })]);
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a')]} />);
    const line = await screen.findByRole('button', { name: /子代理：任務 a/ });
    expect(line).toHaveAccessibleName(/^子代理：任務 a\s*模型：Opus 5\.5，思考強度：High\s*12s/);
    const shown = within(line).getByText('Opus 5.5 · High');
    expect(shown.parentElement).toHaveAttribute('title', '模型：Opus 5.5，思考強度：High');
  });

  it('names only the model when there is no effort', async () => {
    seed([task('a', { model: 'claude-haiku-5-5' })]);
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a')]} />);
    const line = await screen.findByRole('button', { name: /子代理：任務 a/ });
    expect(within(line).getByText('Haiku 5.5').parentElement).toHaveAttribute(
      'title',
      '模型：Haiku 5.5',
    );
  });

  it('says nothing of models before the subagent has, or for tasks side by side', async () => {
    seed([task('a'), task('b', { model: 'claude-opus-5-5', effort: 'high' })]);
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a')]} />);
    expect(await screen.findByRole('button', { name: /子代理：任務 a/ })).not.toHaveAccessibleName(
      /模型/,
    );
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a'), tool('b')]} />);
    expect(await screen.findByRole('button', { name: /2 個背景任務/ })).not.toHaveAccessibleName(
      /模型/,
    );
  });
});

describe('a task that ends while the person is on its row', () => {
  const end = (state: BackgroundTask['state']) =>
    act(() => {
      useChatStore.setState((store) => {
        const chat = store.chats[TAB] ?? INITIAL_CHAT;
        return {
          chats: {
            [TAB]: {
              ...chat,
              tasks: chat.tasks.map((one) => ({ ...one, state, endedAt: 14_000 })),
            },
          },
        };
      });
    });

  it('keeps the focus on it as it moves to the finished ones, after a stop from the keyboard', async () => {
    seed([task('a', { kind: 'shell', state: 'running', endedAt: null, cliId: 'bash_7' })]);
    openPanel();
    const { user } = renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    const stop = await screen.findByRole('button', { name: '停止「任務 a」' });
    stop.focus();
    await user.keyboard('{Enter}');
    end('stopped');
    const head = await screen.findByRole('button', { name: /^任務 a已停止/ });
    expect(head).toHaveFocus();
    expect(head.closest('section')).toHaveTextContent(/^已完成1/);
  });

  it('goes to the finished list’s toggle when that list is folded away', async () => {
    seed([task('a', { kind: 'shell', state: 'running', endedAt: null, cliId: 'bash_7' })]);
    openPanel({ isFinishedOpen: false });
    const { user } = renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    const stop = await screen.findByRole('button', { name: '停止「任務 a」' });
    stop.focus();
    await user.keyboard('{Enter}');
    end('stopped');
    expect(await screen.findByRole('button', { name: /^已完成/ })).toHaveFocus();
  });

  it('leaves the focus alone when it was somewhere else', async () => {
    seed([
      task('a', { kind: 'shell', state: 'running', endedAt: null, cliId: 'bash_7' }),
      task('b', { state: 'running', endedAt: null }),
    ]);
    openPanel();
    renderWithProviders(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    const other = await screen.findByRole('button', { name: /^進行中任務 b/ });
    other.focus();
    end('done');
    expect(await screen.findByRole('button', { name: /^任務 b/ })).toHaveFocus();
    expect(screen.getByRole('button', { name: /^任務 a/ })).not.toHaveFocus();
  });
});
