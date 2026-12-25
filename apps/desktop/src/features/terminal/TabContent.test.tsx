import { act, screen, waitFor } from '@testing-library/react';
import type { Terminal } from '@xterm/xterm';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type ChatItem, type ChatPhase, INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { restartTab } from '@/features/claudeChat/chatStart';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { markSeen } from '@/features/claudeChat/tabActivity';
import { useChatCurtain } from '@/features/claudeChat/useChatCurtain';
import { requestCloseTab } from '@/features/claudeChat/worktree/worktreeClose';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import { apiError } from '@/ipc/errors';
import type { ChatHost, ChatHostRoleState, ChatHostWait } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import { useStartWaits } from './startWait';
import { TabContent } from './TabContent';
import { closeTabByPerson as closeTab } from './tabActions';
import { followDrawing, WAKING } from './terminalCover';
import { type Entry, entries } from './terminalEntries';
import { reconnectTerminal } from './terminalRegistry';
import { type TabPhase, type TerminalTab, useTerminalStore } from './terminalStore';

vi.mock('./TerminalView', () => ({ TerminalView: () => <div data-testid="terminal" /> }));
vi.mock('@/features/claudeChat/ChatView', () => ({
  ChatView: ({ stopped }: { stopped?: ReactNode }) => <div data-testid="chat">{stopped}</div>,
}));
vi.mock('./terminalRegistry', () => ({
  fitTerminal: vi.fn(),
  focusTerminal: vi.fn(),
  reconnectTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  inputTerminal: vi.fn(),
}));
vi.mock('./tabActions', async (original) => ({
  ...(await original<typeof import('./tabActions')>()),
  closeTabByPerson: vi.fn(),
}));
vi.mock('@/features/claudeChat/chatStart', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/chatStart')>()),
  restartTab: vi.fn(async () => {}),
}));
vi.mock('@/features/claudeChat/worktree/worktreeClose', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/worktree/worktreeClose')>()),
  requestCloseTab: vi.fn(),
}));
vi.mock('@/features/claudeChat/tabActivity', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/tabActivity')>()),
  markSeen: vi.fn(),
}));
vi.mock('@/features/claudeChat/useChatCurtain', async (original) => {
  const actual = await original<typeof import('@/features/claudeChat/useChatCurtain')>();
  return { ...actual, useChatCurtain: vi.fn(actual.useChatCurtain) };
});

const FOLDER = '/Users/me/Developer/app';
const launch = (change: Partial<WorktreeLaunch> = {}): WorktreeLaunch => ({
  name: 'fix-login',
  base: 'fresh',
  setsBase: false,
  isExisting: false,
  ...change,
});

function content(options: { worktree?: WorktreeLaunch; phase: TabPhase; chat?: ChatPhase }) {
  const store = useTerminalStore.getState();
  const id = store.openTab(1, 'claude', FOLDER, {
    chat: true,
    ...(options.worktree ? { worktree: options.worktree } : {}),
  });
  store.updateTab(id, { phase: options.phase, exitCode: options.phase === 'exited' ? 0 : null });
  if (options.chat) {
    useChatStore.setState({ chats: { [id]: { ...INITIAL_CHAT, phase: options.chat } } });
  }
  const tab = useTerminalStore.getState().tabs[id] as TerminalTab;
  return { id, ...renderWithProviders(<TabContent tab={tab} view={sampleInstance('work')} />) };
}

/** The tab as the strip passes it on, so a test can move it through its phases. */
function LiveTab({ id }: { id: string }) {
  const tab = useTerminalStore((state) => state.tabs[id]);
  return tab ? <TabContent tab={tab} view={sampleInstance('work')} /> : null;
}

/** As if the tab's host had said since then that its `claude` waits for this. */
function hearWait(id: string, kind: ChatHostWait, since: number) {
  act(() => useStartWaits.setState({ tabs: { [id]: { kind, since } } }));
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  resetChatHosts();
  useChatStore.setState({ chats: {} });
  vi.mocked(restartTab).mockClear();
  vi.mocked(reconnectTerminal).mockClear();
  vi.mocked(closeTab).mockClear();
  vi.mocked(requestCloseTab).mockClear();
  vi.mocked(useChatCurtain).mockClear();
  vi.mocked(markSeen).mockClear();
});

describe('a tab that starts in a new worktree', () => {
  it('says the worktree is being made until the plugin says hello, and waits longer for it', async () => {
    content({ worktree: launch(), phase: 'ready', chat: 'waiting' });
    expect(await screen.findByText('正在建立 worktree…')).toBeInTheDocument();
    expect(screen.queryByText('正在連線…')).toBeNull();
    expect(useChatCurtain).toHaveBeenLastCalledWith('waiting', 20_000);
  });

  it('says so from the moment the tab connects', async () => {
    content({ worktree: launch({ name: null }), phase: 'connecting' });
    expect(await screen.findByText('正在建立 worktree…')).toBeInTheDocument();
  });

  it('shows the conversation once the plugin has said hello', async () => {
    const { id } = content({ worktree: launch(), phase: 'ready', chat: 'active' });
    useChatStore.setState((state) => ({
      chats: { [id]: { ...(state.chats[id] ?? INITIAL_CHAT), pane: 'chat' } },
    }));
    expect(await screen.findByTestId('chat')).toBeInTheDocument();
    expect(screen.queryByText('正在建立 worktree…')).toBeNull();
  });
});

describe('a tab that opens a worktree already there', () => {
  it('only connects, and is given the same time', async () => {
    content({ worktree: launch({ isExisting: true }), phase: 'ready', chat: 'waiting' });
    expect(await screen.findByText('正在連線…')).toBeInTheDocument();
    expect(screen.queryByText('正在建立 worktree…')).toBeNull();
    expect(useChatCurtain).toHaveBeenLastCalledWith('waiting', 20_000);
  });
});

describe('a tab in its folder', () => {
  it('connects as before, behind the short curtain', async () => {
    content({ phase: 'ready', chat: 'starting' });
    expect(await screen.findByText('正在連線…')).toBeInTheDocument();
    expect(useChatCurtain).toHaveBeenLastCalledWith('starting', undefined);
  });
});

describe('a tab whose terminal asks the person something before it begins', () => {
  it('lifts the curtain at once, for the question to be answered', async () => {
    const { id } = content({ phase: 'ready', chat: 'starting' });
    expect(await screen.findByText('正在連線…')).toBeInTheDocument();
    const startPrompt = { title: 'Is this a project you created or one you trust?' };
    act(() => useChatStore.setState({ chats: { [id]: { ...INITIAL_CHAT, startPrompt } } }));
    expect(screen.queryByText('正在連線…')).toBeNull();
    expect(screen.queryByTestId('chat')).toBeNull();
  });
});

describe('a tab whose claude waits for its conversations', () => {
  const MOVING = '正在等這個帳號的對話搬到這台電腦，搬完就開啟…';

  it.each<[string, Parameters<typeof content>[0], string]>([
    ['while it connects', { phase: 'connecting' }, '正在連線…'],
    ['rather than its worktree', { worktree: launch(), phase: 'connecting' }, '正在建立 worktree…'],
    ['behind the curtain', { phase: 'ready', chat: 'waiting' }, '正在連線…'],
  ])('says so %s, once that takes long', async (_name, options, before) => {
    const { id } = content(options);
    expect(await screen.findByText(before)).toBeInTheDocument();
    hearWait(id, 'conversations_moving', Date.now());
    expect(screen.getByText(before)).toBeInTheDocument();
    hearWait(id, 'conversations_moving', Date.now() - 60_000);
    const said = await screen.findByText(MOVING);
    expect(said.parentElement).toHaveAttribute('role', 'status');
    expect(screen.queryByText(before)).toBeNull();
  });
});

describe('the terminal under what covers a tab', () => {
  const layer = () => screen.getByTestId('terminal').parentElement;

  it('is marked overlaid while Claude Code installs, so a wallpaper shows instead of it', async () => {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true });
    const work = sampleInstance('work');
    const view = {
      ...work,
      status: {
        ...work.status,
        state: { kind: 'running' as const },
        setup: { kind: 'running' as const, step: 'claudeCode' as const },
      },
    };
    const tab = useTerminalStore.getState().tabs[id] as TerminalTab;
    renderWithProviders(<TabContent tab={tab} view={view} />);
    expect(await screen.findByRole('heading', { name: /安裝 Claude Code/ })).toBeInTheDocument();
    expect(layer()).toHaveAttribute('data-overlaid');
  });

  it('is marked while the tab connects and behind the curtain', async () => {
    const { id } = content({ phase: 'ready', chat: 'starting' });
    expect(await screen.findByText('正在連線…')).toBeInTheDocument();
    expect(layer()).toHaveAttribute('data-overlaid');
    act(() =>
      useChatStore.setState({ chats: { [id]: { ...INITIAL_CHAT, phase: 'unavailable' } } }),
    );
    await waitFor(() => expect(screen.queryByText('正在連線…')).toBeNull());
    expect(layer()).not.toHaveAttribute('data-overlaid');
  });

  it('stays marked past the curtain until its claude starts, which its host says', async () => {
    const { useChatCurtain: curtain } = await vi.importActual<
      typeof import('@/features/claudeChat/useChatCurtain')
    >('@/features/claudeChat/useChatCurtain');
    vi.mocked(useChatCurtain).mockReturnValue(false);
    try {
      const { id, unmount } = content({ phase: 'ready', chat: 'waiting' });
      const hold = (state: ChatHostRoleState) => {
        const terminal = { state, first: 0, next: 0, size: null, hasViewer: true };
        const host = liveHost({ id }, { engine: 'daemon', terminal });
        act(() => holdChatHost(id, host, fakeClient().client));
      };
      expect(await screen.findByTestId('terminal')).toBeInTheDocument();
      hold({ kind: 'starting' });
      expect(await screen.findByText('正在連線…')).toBeInTheDocument();
      expect(layer()).toHaveAttribute('data-overlaid');

      hold({ kind: 'running' });
      await waitFor(() => expect(screen.queryByText('正在連線…')).toBeNull());
      expect(layer()).not.toHaveAttribute('data-overlaid');
      // The curtain put back below has other hooks than this one.
      unmount();
    } finally {
      vi.mocked(useChatCurtain).mockImplementation(curtain);
    }
  });

  it('is covered while the chat shows, and waits unseen for its redraw when shown again', async () => {
    const { id } = content({ phase: 'ready', chat: 'active' });
    const written = new Set<() => void>();
    const listen = (listeners: Set<() => void>) => (listener: () => void) => {
      listeners.add(listener);
      return { dispose: () => listeners.delete(listener) };
    };
    const element = document.createElement('div');
    const terminal = {
      onWriteParsed: listen(written),
      onResize: listen(new Set()),
      onRender: listen(new Set()),
    } as unknown as Terminal;
    entries.set(id, { element, terminal } as unknown as Entry);
    const following = followDrawing(terminal);
    const showPane = (pane: 'chat' | 'terminal') =>
      act(() =>
        useChatStore.setState((state) => ({
          chats: { [id]: { ...(state.chats[id] ?? INITIAL_CHAT), pane } },
        })),
      );

    showPane('chat');
    expect(await screen.findByTestId('chat')).toBeInTheDocument();
    expect(layer()).toHaveAttribute('data-covered');
    for (const listener of written) listener();

    showPane('terminal');
    expect(layer()).not.toHaveAttribute('data-covered');
    expect(element).toHaveAttribute(WAKING);
    following.dispose();
    entries.delete(id);
  });
});

describe('a tab whose session ended', () => {
  it('starts again in the same worktree', async () => {
    const worktree = launch();
    const { id, user } = content({ worktree, phase: 'exited' });
    await user.click(await screen.findByRole('button', { name: '重新開啟' }));
    await waitFor(() =>
      expect(restartTab).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({ id, worktree }),
        expect.objectContaining({ instance: sampleInstance('work').instance.id }),
        { kind: 'claude', cwd: FOLDER },
        false,
      ),
    );
  });

  it('takes up its own conversation, where it is saved, instead of starting empty', async () => {
    // A sub-session: started fresh by Claude, in a worktree, and its task went in.
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, {
      chat: true,
      parent: store.openTab(1, 'claude', FOLDER, { chat: true }),
      worktree: launch(),
    });
    store.holdSession(id, 'sub-session-id');
    store.updateTab(id, { phase: 'exited', exitCode: 0 });
    const { user } = renderWithProviders(<LiveTab id={id} />);
    await user.click(await screen.findByRole('button', { name: '重新開啟' }));
    await waitFor(() =>
      expect(restartTab).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({ id, resume: 'sub-session-id' }),
        expect.anything(),
        { kind: 'claude', cwd: FOLDER },
        false,
      ),
    );
  });

  it('makes a fork again from the original when nothing new was said in it', async () => {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true, resume: 'original', fork: true });
    store.updateTab(id, { phase: 'failed', error: { code: 'disconnected', message: 'gone' } });
    const { user } = renderWithProviders(<LiveTab id={id} />);
    await user.click((await screen.findAllByRole('button', { name: '重試' }))[0] as HTMLElement);
    await waitFor(() =>
      expect(restartTab).toHaveBeenCalledWith(
        expect.objectContaining({ id, resume: 'original', fork: true }),
        expect.anything(),
        { kind: 'claude', cwd: FOLDER },
        false,
      ),
    );
  });

  it('only opens the worktree again that its first session made', async () => {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true, worktree: launch() });
    store.updateTab(id, { phase: 'ready' });
    useChatStore.setState({
      chats: { [id]: { ...INITIAL_CHAT, phase: 'active', hasAnnouncedWorktree: true } },
    });
    renderWithProviders(<LiveTab id={id} />);
    await screen.findByTestId('terminal');
    // Reopened, the tab connects again and its chat starts over.
    act(() => {
      useTerminalStore.getState().updateTab(id, { phase: 'connecting' });
      useChatStore.setState({ chats: { [id]: { ...INITIAL_CHAT, phase: 'waiting' } } });
    });
    expect(await screen.findByText('正在連線…')).toBeInTheDocument();
    expect(screen.queryByText('正在建立 worktree…')).toBeNull();
  });

  it('closes at once from its own button: there is no session left to ask about', async () => {
    const { id, user } = content({ worktree: launch(), phase: 'exited' });
    await user.click(await screen.findByRole('button', { name: '關閉' }));
    expect(closeTab).toHaveBeenCalledExactlyOnceWith(id);
    expect(requestCloseTab).not.toHaveBeenCalled();
  });
});

describe('a chat tab that ended with its conversation loaded', () => {
  const SESSION = '33333333-2222-4333-8444-555555555555';
  const said: ChatItem = { kind: 'user', id: 'user-1', text: 'fix the login', images: [] };
  const started: ChatItem = {
    kind: 'notice',
    id: 'n1',
    code: 'host_ended',
    detail: 'daemon_restarted',
  };
  const STATUS = '帳號已停止，工作階段已結束';
  const AFTER_CONTINUE = '繼續後能看更早的';

  function running(items: readonly ChatItem[], options: { resume?: string } = {}) {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true, ...options });
    store.updateTab(id, { phase: 'ready' });
    showChat(id, { items });
    return { id, ...renderWithProviders(<LiveTab id={id} />) };
  }
  const change = (id: string, patch: Partial<TerminalTab>) =>
    act(() => useTerminalStore.getState().updateTab(id, patch));

  it('goes on showing it, and says there why it stopped', async () => {
    const { id, user } = running([said]);
    const chat = await screen.findByTestId('chat');
    expect(chat).toBeEmptyDOMElement();
    change(id, { endedByStop: true });
    act(() => patchChat(id, { phase: 'unavailable', reason: 'bridge_ended' }));
    expect(screen.getByTestId('chat')).toBe(chat);
    expect(screen.getByText(STATUS)).toBeInTheDocument();
    // Its session has not gone yet: nothing can be started in its place.
    expect(screen.getByRole('button', { name: '繼續' })).toBeDisabled();
    change(id, { phase: 'exited', exitCode: 0 });
    expect(screen.getByTestId('chat')).toBe(chat);
    expect(screen.getAllByRole('status')).toHaveLength(1);
    expect(screen.queryByRole('button', { name: '重新開啟' })).toBeNull();
    await user.click(screen.getByRole('button', { name: '繼續' }));
    await waitFor(() => expect(restartTab).toHaveBeenCalledTimes(1));
  });

  it('shows its last screen where the person asks for it, under its usual bar', async () => {
    const { id } = running([said]);
    await screen.findByTestId('chat');
    change(id, { phase: 'exited', exitCode: 1 });
    act(() => patchChat(id, { phase: 'unavailable', pane: 'terminal' }));
    expect(screen.queryByTestId('chat')).toBeNull();
    expect(screen.getByRole('status')).toHaveTextContent('工作階段已結束，離開碼 1');
    expect(screen.getByRole('status')).not.toHaveTextContent('更早');
    expect(screen.getByRole('button', { name: '重新開啟' })).toBeInTheDocument();
  });

  it.each<[string, readonly ChatItem[]]>([
    ['nothing of it was loaded', []],
    ['all there is of it is where it runs', [started]],
  ])('is left to its last screen when %s, and says when it can be read', async (_name, items) => {
    const { id } = running(items, { resume: SESSION });
    await screen.findByTestId('chat');
    change(id, { phase: 'exited', exitCode: 0 });
    expect(screen.queryByTestId('chat')).toBeNull();
    expect(screen.getByRole('status')).toHaveTextContent('工作階段已結束');
    expect(await screen.findByText(AFTER_CONTINUE)).toBeInTheDocument();
  });

  it('says nothing of earlier messages where there never were any', async () => {
    const { id } = running([]);
    await screen.findByTestId('chat');
    change(id, { phase: 'exited', exitCode: 0 });
    expect(screen.getByRole('status')).toHaveTextContent('工作階段已結束');
    expect(screen.queryByText(AFTER_CONTINUE)).toBeNull();
  });
});

describe('a tab whose conversation has no record any more', () => {
  const SESSION = '33333333-2222-4333-8444-555555555555';
  const GONE = '找不到這段對話的紀錄';

  /** Ended with its host's terminal as given. */
  function ended(state: ChatHostRoleState) {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true, resume: SESSION });
    const terminal = { state, first: 0, next: 0, size: null, hasViewer: false };
    const host = liveHost(
      { id },
      { state: { kind: 'ended', endedBy: 'exited' }, engine: 'daemon', terminal },
    );
    holdChatHost(id, host, fakeClient().client);
    store.updateTab(id, { phase: 'exited', exitCode: 1 });
    return { id, ...renderWithProviders(<LiveTab id={id} />) };
  }
  const gone = () =>
    ended({
      kind: 'failed',
      error: apiError('not_found', 'gone', { what: 'conversation', reference: SESSION }),
    });

  it('says so in place of an empty terminal, and takes it up once more when asked', async () => {
    const { id, user } = gone();
    expect(await screen.findByRole('status')).toHaveTextContent(GONE);
    expect(screen.queryByTestId('terminal')).toBeNull();
    expect(screen.queryByRole('button', { name: '重新開啟' })).toBeNull();
    expect(Object.keys(useTerminalStore.getState().tabs)).toEqual([id]);
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    await waitFor(() =>
      expect(restartTab).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({ id, resume: SESSION }),
        expect.anything(),
        { kind: 'claude', cwd: FOLDER },
        false,
      ),
    );
  });

  it('starts a new one beside it in the same folder, only when asked', async () => {
    const { id, user } = gone();
    await user.click(await screen.findByRole('button', { name: '開新對話' }));
    const { tabs, active } = useTerminalStore.getState();
    const opened = tabs[active[1] ?? ''];
    expect(opened).toMatchObject({ kind: 'claude', chat: true, cwd: FOLDER });
    expect(opened?.id).not.toBe(id);
    expect(opened?.resume).toBeUndefined();
    expect(restartTab).not.toHaveBeenCalled();
  });

  it.each<[string, ChatHostRoleState]>([
    ['one that just ended', { kind: 'exited', status: { code: 1 } }],
    [
      'one that failed over something else',
      { kind: 'failed', error: apiError('not_found', 'gone', { what: 'instance' }) },
    ],
  ])('leaves %s as it was', async (_name, state) => {
    ended(state);
    expect(await screen.findByRole('button', { name: '重新開啟' })).toBeInTheDocument();
    expect(screen.getByTestId('terminal')).toBeInTheDocument();
    expect(screen.queryByText(GONE)).toBeNull();
  });
});

describe('a tab whose conversations folder is not connected yet', () => {
  const SESSION = '33333333-2222-4333-8444-555555555555';
  const AWAY = apiError('conversations_not_mounted', 'not mounted');

  /** The tab ended, its host's terminal refused so. */
  function refuse(id: string, change: Partial<ChatHost> = {}) {
    const state: ChatHostRoleState = { kind: 'failed', error: AWAY };
    const terminal = { state, first: 0, next: 0, size: null, hasViewer: false };
    const host = liveHost({ id }, { engine: 'daemon', terminal, ...change });
    holdChatHost(id, host, fakeClient().client);
    useTerminalStore.getState().updateTab(id, { phase: 'exited' });
  }

  it.each<[string, (id: string) => void]>([
    ['its host says so', (id) => refuse(id)],
    [
      'it was rebuilt in vain',
      (id) => {
        const at = '2026-12-05T10:00:00Z';
        refuse(id, { recovery: { state: 'stopped', cause: 'claudeEnded', attempt: 3, at } });
      },
    ],
    [
      'its start was refused',
      (id) => useTerminalStore.getState().updateTab(id, { phase: 'failed', error: AWAY }),
    ],
  ])('says why it was not started when %s, and tries again when asked', async (_name, end) => {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true, resume: SESSION });
    end(id);
    const { user } = renderWithProviders(<LiveTab id={id} />);
    expect(await screen.findByRole('status')).toHaveTextContent('對話資料夾還沒接上');
    expect(screen.queryByTestId('terminal')).toBeNull();
    expect(restartTab).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    await waitFor(() =>
      expect(restartTab).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({ id, resume: SESSION }),
        expect.anything(),
        { kind: 'claude', cwd: FOLDER },
        false,
      ),
    );
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(closeTab).toHaveBeenCalledExactlyOnceWith(id);
  });
});

describe('a tab of a copy the company keeps stopped here', () => {
  it('says why it could not open and offers only to close it', async () => {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true });
    store.updateTab(id, {
      phase: 'failed',
      error: { code: 'account_copy_restricted', message: 'refused' },
    });
    const { user } = renderWithProviders(<LiveTab id={id} />);
    expect(await screen.findByText('無法開啟')).toBeVisible();
    expect(
      screen.getByText(
        '這個帳號登入的是公司管理的 Claude 帳號。公司不允許匯出、匯入或在這裡使用這類帳號的副本。如有需要，請洽詢公司。',
      ),
    ).toBeVisible();
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull();
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(closeTab).toHaveBeenCalledExactlyOnceWith(id);
  });
});

describe('a turn that ended while nobody looked', () => {
  function unseen(hasUnseenEnd: boolean) {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true });
    store.updateTab(id, { phase: 'ready' });
    useChatStore.setState({
      chats: { [id]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', hasUnseenEnd } },
    });
    return id;
  }

  it('is seen as soon as the tab is on screen in a window that has the focus', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const id = unseen(true);
    renderWithProviders(<LiveTab id={id} />);
    await screen.findByTestId('chat');
    expect(markSeen).toHaveBeenCalledWith(id);
  });

  it('waits for the window to get the focus back, whichever pane shows', async () => {
    const hasFocus = vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const id = unseen(true);
    useChatStore.setState((state) => ({
      chats: { [id]: { ...(state.chats[id] ?? INITIAL_CHAT), pane: 'terminal' } },
    }));
    renderWithProviders(<LiveTab id={id} />);
    await screen.findByTestId('terminal');
    expect(markSeen).not.toHaveBeenCalled();

    hasFocus.mockReturnValue(true);
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    expect(markSeen).toHaveBeenCalledWith(id);
  });

  it('is checked again when the window is shown again', async () => {
    const hasFocus = vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const id = unseen(true);
    renderWithProviders(<LiveTab id={id} />);
    await screen.findByTestId('chat');
    hasFocus.mockReturnValue(true);
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    expect(markSeen).toHaveBeenCalledWith(id);
  });

  it('is seen at once when the turn ends in front of the person', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const id = unseen(false);
    renderWithProviders(<LiveTab id={id} />);
    await screen.findByTestId('chat');
    expect(markSeen).not.toHaveBeenCalled();
    act(() => {
      useChatStore.setState((state) => ({
        chats: { [id]: { ...(state.chats[id] ?? INITIAL_CHAT), hasUnseenEnd: true } },
      }));
    });
    expect(markSeen).toHaveBeenCalledExactlyOnceWith(id);
  });

  it('is seen in the terminal its conversation goes on in too', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const chat = unseen(true);
    patchChat(chat, { sessionId: 'said-before' });
    const terminal = useTerminalStore.getState().openTab(1, 'shell', FOLDER, {
      continues: { provider: 'codex', session: 'said-before', folder: FOLDER },
    });
    useTerminalStore.getState().updateTab(terminal, { phase: 'ready' });
    renderWithProviders(<LiveTab id={terminal} />);
    await screen.findByTestId('terminal');
    expect(markSeen).toHaveBeenCalledExactlyOnceWith(chat);
  });

  it('asks nothing while there is nothing to see', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const id = unseen(false);
    renderWithProviders(<LiveTab id={id} />);
    await screen.findByTestId('chat');
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    expect(markSeen).not.toHaveBeenCalled();
  });
});

describe('a tab the background service holds', () => {
  function held(phase: TabPhase, state: NonNullable<TerminalTab['held']>) {
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', FOLDER, { chat: true });
    store.updateTab(id, { phase, held: state });
    return { id, ...renderWithProviders(<LiveTab id={id} />) };
  }

  it('is covered while its terminal attaches again', async () => {
    held('connecting', { kind: 'attaching' });
    expect(await screen.findByText('正在接回…')).toBeInTheDocument();
    expect(screen.queryByText('正在連線…')).toBeNull();
  });

  it('says what its claude waits for instead, once that takes long', async () => {
    const { id } = held('connecting', { kind: 'attaching' });
    expect(await screen.findByText('正在接回…')).toBeInTheDocument();
    hearWait(id, 'conversations_not_mounted', Date.now() - 60_000);
    expect(await screen.findByText('正在等這台電腦的對話資料夾接上…')).toBeInTheDocument();
    expect(screen.queryByText('正在接回…')).toBeNull();
  });

  it('says why it was interrupted while the app was away, and continues its conversation', async () => {
    const { id, user } = held('exited', { kind: 'ended', reason: 'daemon_restarted' });
    expect(await screen.findByText('已中斷：背景服務重新啟動了')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '重新開啟' })).toBeNull();
    await user.click(screen.getByRole('button', { name: '繼續' }));
    await waitFor(() =>
      expect(restartTab).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({ id }),
        expect.anything(),
        { kind: 'claude', cwd: FOLDER },
        false,
      ),
    );
  });

  it('says plainly when its program ended by itself, and when another window took it', async () => {
    held('exited', { kind: 'ended', reason: 'exited' });
    expect(await screen.findByText('工作階段已結束')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '繼續' })).toBeInTheDocument();
    held('exited', { kind: 'takenOver' });
    expect(await screen.findByText('已由另一個視窗接手')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '接回' })).toBeInTheDocument();
  });
});
