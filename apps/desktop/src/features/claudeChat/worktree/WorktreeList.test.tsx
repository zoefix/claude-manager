import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useSidebarStore } from '@/features/sidebar/sidebarStore';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { SessionSummary } from '../history/historyProtocol';
import { NO_HISTORY, useHistoryStore } from '../history/historyStore';
import { ChatLists, WorktreeList } from './WorktreeList';
import {
  openWorktreeChat,
  refreshWorktrees,
  removeWorktree,
  resumeWorktree,
  setEmptySegment,
} from './worktreeActions';
import type { RepoInfo, WorktreeRow } from './worktreeModel';
import { type TabWorktrees, useWorktreeStore } from './worktreeStore';

vi.mock('./worktreeActions', async () => {
  const { useWorktreeStore: store } = await import('./worktreeStore');
  return {
    openWorktreeChat: vi.fn(),
    refreshWorktrees: vi.fn(),
    removeWorktree: vi.fn(async () => ({ ok: true, reason: '', isBranchDeleted: true })),
    resumeWorktree: vi.fn(),
    setEmptySegment: vi.fn((tabId: string, segment: TabWorktrees['segment']) =>
      store.getState().update(tabId, (worktrees) => ({ ...worktrees, segment })),
    ),
  };
});
vi.mock('@/features/terminal/tabActions', () => ({ openTerminalTab: vi.fn() }));
vi.mock('../history/historyActions', async (original) => ({
  ...(await original<typeof import('../history/historyActions')>()),
  previewSession: vi.fn(),
  refreshSessions: vi.fn(),
}));

const TAB = 'tab';
const OTHER = 'other';
const SLOT = sampleInstance('work').instance.slot;
const FOLDER = '/Users/me/Developer/app';
const NOW = Date.now();
const MINUTE = 60_000;
const READY: RepoInfo = {
  state: 'ready',
  root: FOLDER,
  branch: 'feature/login-timeout',
  head: '6ab2677',
  defaultBranch: 'main',
  isIgnored: true,
};

function terminalTab(id: string, change: Partial<TerminalTab> = {}): TerminalTab {
  return {
    id,
    slot: SLOT,
    kind: 'claude',
    cwd: FOLDER,
    chat: true,
    title: 'app',
    phase: 'ready',
    exitCode: null,
    endedByStop: false,
    error: null,
    ...change,
  };
}

function worktree(name: string, change: Partial<WorktreeRow> = {}): WorktreeRow {
  return {
    path: `${FOLDER}/.claude/worktrees/${name}`,
    name,
    branch: `worktree-${name}`,
    changes: 0,
    ahead: 0,
    lastActiveAt: NOW - 5 * MINUTE,
    session: `0189d28e-3853-4c72-9610-8eb628e2a5d${name.length % 10}`,
    isBusy: false,
    isLocked: false,
    ...change,
  };
}

const FIX = worktree('fix-login', { changes: 3, ahead: 2, lastActiveAt: NOW - 2 * MINUTE });
const BENCH = worktree('bench-cache', { ahead: 0, lastActiveAt: NOW - 26 * 60 * MINUTE });
const TIDY = worktree('tidy-docs', { provider: 'codex' });
/** As `codex --worktree` makes one for itself. */
const CODEXS = worktree('8f5e', {
  path: '/home/me/.codex/worktrees/8f5e/app',
  branch: null,
  provider: 'codex',
  keeper: 'codex',
});
const COLLAB = worktree('cm-work-12', {
  branch: 'cm/work/12',
  lastActiveAt: null,
  session: null,
});

const seed = (patch: Partial<TabWorktrees>) =>
  act(() => useWorktreeStore.getState().update(TAB, (worktrees) => ({ ...worktrees, ...patch })));

function sessions(count: number): SessionSummary[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `s${index}`,
    title: `Conversation ${index + 1}`,
    prompt: '',
    updatedAt: NOW - index * MINUTE,
  }));
}

const seedHistory = (list: readonly SessionSummary[]) =>
  act(() =>
    useHistoryStore
      .getState()
      .update(TAB, () => ({ ...NO_HISTORY, listState: 'ready', sessions: list })),
  );

/** Another live tab of the account whose session is in `row`. */
function tabIn(row: WorktreeRow) {
  act(() => {
    useTerminalStore.setState((state) => ({
      tabs: { ...state.tabs, [OTHER]: terminalTab(OTHER) },
    }));
    useChatStore.setState((state) => ({
      chats: {
        ...state.chats,
        [OTHER]: {
          ...INITIAL_CHAT,
          phase: 'active',
          worktree: {
            path: row.path,
            name: row.name,
            branch: row.branch,
            isManaged: true,
            changes: row.changes,
            insertions: null,
            deletions: null,
            ahead: row.ahead,
          },
        },
      },
    }));
  });
}

async function list(isNarrow = false, connection?: MockConnection) {
  const rendered = renderWithProviders(<WorktreeList tabId={TAB} isNarrow={isNarrow} />, {
    ...(connection ? { connection } : {}),
  });
  await waitFor(() => expect(rendered.container.querySelector('.list')).not.toBeNull());
  return rendered;
}

const rowOf = (name: string) => {
  const item = screen.getByText(name).closest('li');
  if (!item) throw new Error(`no row for ${name}`);
  return item;
};

const statusOf = (name: string) => rowOf(name).querySelector('.status')?.textContent ?? '';

beforeEach(() => {
  vi.clearAllMocks();
  useTerminalStore.setState({ tabs: { [TAB]: terminalTab(TAB) }, active: { [SLOT]: TAB } });
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
  seed({ repo: READY, repoState: 'ready', listState: 'ready', hasDetail: true });
});

afterEach(() => {
  toastQueue.clear();
  useWorktreeStore.getState().remove(TAB);
  useHistoryStore.getState().remove(TAB);
  useTerminalStore.setState({ tabs: {}, active: {} });
  useChatStore.setState({ chats: {} });
});

describe('the lists under the greeting', () => {
  it('are the recent conversations alone until the repository has worktrees', async () => {
    seedHistory(sessions(2));
    renderWithProviders(<ChatLists tabId={TAB} />);
    expect(await screen.findByRole('heading', { name: '最近的對話' })).toBeInTheDocument();
    expect(screen.getByText('Conversation 1')).toBeInTheDocument();
    expect(screen.queryByRole('tablist')).toBeNull();
    expect(screen.queryByRole('tabpanel')).toBeNull();
  });

  it('stay that way for a folder that is no repository, whatever was asked for', async () => {
    seed({ repo: { ...READY, state: 'not_repository', root: null }, segment: 'worktrees' });
    seedHistory(sessions(1));
    renderWithProviders(<ChatLists tabId={TAB} />);
    expect(await screen.findByText('Conversation 1')).toBeInTheDocument();
    expect(screen.queryByRole('tablist')).toBeNull();
  });

  it('are the same in a tab with Codex', async () => {
    act(() => useTerminalStore.getState().updateTab(TAB, { provider: 'codex' }));
    seed({ rows: [FIX, BENCH], segment: 'worktrees' });
    renderWithProviders(<ChatLists tabId={TAB} />);
    const worktrees = await screen.findByRole('tab', { name: 'Worktree 2' });
    expect(worktrees).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('fix-login')).toBeInTheDocument();
  });

  it('get two tabs once there are worktrees, and the arrows move between them', async () => {
    seed({ rows: [FIX, BENCH, COLLAB] });
    seedHistory(sessions(2));
    const { user } = renderWithProviders(<ChatLists tabId={TAB} />);
    const recent = await screen.findByRole('tab', { name: '最近的對話' });
    const worktrees = screen.getByRole('tab', { name: 'Worktree 3' });
    expect(recent).toHaveAttribute('aria-selected', 'true');
    expect(worktrees).toHaveAttribute('tabindex', '-1');
    // The tab names the list now: it has no heading of its own.
    expect(screen.queryByRole('heading', { name: '最近的對話' })).toBeNull();
    expect(screen.getByRole('tabpanel', { name: '最近的對話' })).toHaveTextContent(
      'Conversation 1',
    );

    await user.tab();
    expect(recent).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(setEmptySegment).toHaveBeenCalledWith(TAB, 'worktrees');
    expect(worktrees).toHaveFocus();
    expect(worktrees).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tabpanel', { name: 'Worktree 3' })).toHaveTextContent('fix-login');
    expect(screen.queryByText('Conversation 1')).toBeNull();

    await user.keyboard('{ArrowLeft}');
    expect(recent).toHaveFocus();
    expect(screen.getByText('Conversation 1')).toBeInTheDocument();
    await user.keyboard('{End}');
    expect(worktrees).toHaveFocus();
    await user.click(recent);
    expect(recent).toHaveAttribute('aria-selected', 'true');
  });

  it('say so under the tabs when there is no conversation yet', async () => {
    seed({ rows: [FIX] });
    seedHistory([]);
    renderWithProviders(<ChatLists tabId={TAB} />);
    expect(await screen.findByRole('tabpanel')).toHaveTextContent('這個資料夾還沒有過去的對話。');
  });

  it('show the worktrees when asked for them, even before there are any', async () => {
    seed({ rows: [], segment: 'worktrees' });
    renderWithProviders(<ChatLists tabId={TAB} />);
    // No count to show yet.
    expect(await screen.findByRole('tab', { name: 'Worktree' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    expect(screen.getByRole('tabpanel')).toHaveTextContent('這個儲存庫還沒有 worktree。');
  });

  it('keep the way to every conversation of the folder, in the list, beside the tabs', async () => {
    seed({ rows: [FIX] });
    seedHistory(sessions(7));
    const { user } = renderWithProviders(<ChatLists tabId={TAB} />);
    await user.click(await screen.findByRole('button', { name: '查看全部' }));
    expect(useSidebarStore.getState().reveal).toEqual({
      account: sampleInstance('work').instance.id,
      project: FOLDER,
      at: expect.any(Number),
    });

    await user.click(screen.getByRole('tab', { name: 'Worktree 1' }));
    expect(screen.queryByRole('button', { name: '查看全部' })).toBeNull();
  });
});

describe('the worktree list', () => {
  it('reads what each worktree holds when it shows and when the window comes back', async () => {
    seed({ rows: [FIX] });
    await list();
    expect(refreshWorktrees).toHaveBeenCalledTimes(1);
    expect(refreshWorktrees).toHaveBeenCalledWith(TAB, true);

    fireEvent(window, new Event('focus'));
    expect(refreshWorktrees).toHaveBeenCalledTimes(2);
  });

  it('lists the newest activity first, then those never used, by name', async () => {
    seed({
      rows: [
        worktree('zeta', { lastActiveAt: null }),
        BENCH,
        worktree('alpha', { lastActiveAt: null }),
        FIX,
      ],
    });
    await list();
    const names = screen.getAllByRole('listitem').map((item) => item.querySelector('.name'));
    expect(names.map((name) => name?.textContent)).toEqual([
      'fix-login',
      'bench-cache',
      'alpha',
      'zeta',
    ]);
  });

  it.each([
    [{ changes: 3, ahead: 2 }, '3 個變更 · 2 個 commit'],
    [{ changes: 0, ahead: 2 }, '2 個 commit'],
    [{ changes: 1, ahead: 0 }, '1 個變更'],
    [{ changes: 0, ahead: 0 }, '乾淨'],
    [{ changes: null, ahead: null }, '狀態不明'],
    [{ changes: null, ahead: 0 }, '狀態不明'],
    [{ changes: null, ahead: 4 }, '4 個 commit'],
    [{ changes: 2, ahead: 0, isBusy: true }, '使用中 · 2 個變更'],
    [{ changes: 0, ahead: 0, isLocked: true }, '使用中 · 乾淨'],
  ] as const)('says %j as "%s"', async (state, text) => {
    seed({ rows: [worktree('fix-login', state)] });
    await list();
    expect(statusOf('fix-login')).toBe(text);
  });

  it('puts collaboration first, and says in use for a worktree a tab is in', async () => {
    seed({ rows: [FIX, COLLAB] });
    tabIn(FIX);
    await list();
    expect(statusOf('cm-work-12')).toBe('協作 · 乾淨');
    expect(statusOf('fix-login')).toBe('使用中 · 3 個變更 · 2 個 commit');
    // The dot only catches the eye; the words say it.
    expect(rowOf('fix-login').querySelector('.status [aria-hidden="true"]')).not.toBeNull();
    expect(rowOf('cm-work-12').querySelector('.status [aria-hidden="true"]')).toBeNull();
  });

  it('says only who uses a worktree until git has been asked what each holds', async () => {
    seed({
      hasDetail: false,
      rows: [worktree('fix-login', { changes: null, ahead: null, isBusy: true }), BENCH],
    });
    await list();
    expect(statusOf('fix-login')).toBe('使用中');
    expect(statusOf('bench-cache')).toBe('');
  });

  it('shows the branch, or that there is none, and when it was last used', async () => {
    seed({ rows: [FIX, worktree('detached', { branch: null, lastActiveAt: null })] });
    await list();
    expect(within(rowOf('fix-login')).getByText('worktree-fix-login')).toBeInTheDocument();
    expect(within(rowOf('fix-login')).getByText('2 分鐘前')).toBeInTheDocument();
    expect(within(rowOf('detached')).getByText('沒有分支')).toBeInTheDocument();
    expect(rowOf('detached').querySelector('time')).toBeNull();
  });

  it('says when there are none, when they cannot be read, and when the list is cut short', async () => {
    seed({ rows: [] });
    const { user } = await list();
    expect(screen.getByText('這個儲存庫還沒有 worktree。')).toBeInTheDocument();

    seed({ listState: 'failed' });
    expect(screen.getByText('讀不到 worktree 清單。')).toBeInTheDocument();
    vi.mocked(refreshWorktrees).mockClear();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(refreshWorktrees).toHaveBeenCalledWith(TAB, true);

    seed({ listState: 'ready', rows: [FIX, BENCH], isListPartial: true });
    expect(screen.getByText('只列出前 2 個 worktree。')).toBeInTheDocument();
  });

  it('waits quietly while the first answer is on its way', async () => {
    seed({ rows: [], listState: 'loading' });
    const { container } = await list();
    expect(container.querySelector('.skeleton')).toHaveAttribute('aria-hidden', 'true');
    expect(screen.queryByText('這個儲存庫還沒有 worktree。')).toBeNull();
  });
});

describe('what a row does', () => {
  it('resumes from its name and its button, and starts a new conversation beside it', async () => {
    seed({ rows: [FIX] });
    const { user } = await list();
    const row = within(rowOf('fix-login'));
    await user.click(row.getByRole('button', { name: 'fix-login，接回對話' }));
    await waitFor(() => expect(resumeWorktree).toHaveBeenCalledWith(TAB, FIX, {}));

    await user.click(row.getByRole('button', { name: '接回對話' }));
    await waitFor(() => expect(resumeWorktree).toHaveBeenCalledTimes(2));
    await user.click(row.getByRole('button', { name: '開新對話' }));
    expect(openWorktreeChat).toHaveBeenCalledWith(TAB, FIX);
    expect(row.queryByRole('button', { name: '前往分頁' })).toBeNull();
  });

  it('asks first when its conversation is open somewhere else', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const real = connection.client.call.bind(connection.client);
    const there = [{ instance: ids.work, busy: false, desktop: true }];
    vi.spyOn(connection.client, 'call').mockImplementation(((method, params) =>
      method === 'conversations.inUse'
        ? Promise.resolve(there)
        : real(method, params)) as DaemonClient['call']);
    seed({ rows: [FIX] });
    const { user } = await list(false, connection);
    await user.click(within(rowOf('fix-login')).getByRole('button', { name: '接回對話' }));
    const dialog = await screen.findByRole('alertdialog', { name: /Work 的桌面版.*使用中/ });
    expect(resumeWorktree).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: '分岔成新的對話' }));
    expect(resumeWorktree).toHaveBeenCalledExactlyOnceWith(TAB, FIX, { fork: true });
  });

  it('says whom the last conversation is with where the account has two agents', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.play(SLOT, 'signedIn');
    seed({ rows: [FIX, TIDY, COLLAB] });
    await list(false, connection);
    const named = await screen.findByRole('button', { name: 'tidy-docs，Codex，接回對話' });
    expect(named).toHaveTextContent('Codex');
    expect(screen.getByRole('button', { name: 'fix-login，Claude，接回對話' })).toBeEnabled();
    // Nobody has spoken there yet.
    expect(rowOf('cm-work-12')).not.toHaveTextContent(/Claude|Codex/);
  });

  it('takes up one with Codex at once, which more than one program can have open', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    seed({ rows: [TIDY] });
    const { user } = await list(false, connection);
    await user.click(within(rowOf('tidy-docs')).getByRole('button', { name: '接回對話' }));
    expect(resumeWorktree).toHaveBeenCalledExactlyOnceWith(TAB, TIDY, {});
    expect(call.mock.calls.map(([method]) => method)).not.toContain('conversations.inUse');
  });

  it('shows that it is looking while nobody has said yet where its conversation is', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const real = connection.client.call.bind(connection.client);
    let answer = (_places: []) => {};
    vi.spyOn(connection.client, 'call').mockImplementation(((method, params) =>
      method === 'conversations.inUse'
        ? new Promise<[]>((resolve) => {
            answer = resolve;
          })
        : real(method, params)) as DaemonClient['call']);
    seed({ rows: [FIX] });
    const { user } = await list(false, connection);
    const row = rowOf('fix-login');
    expect(row).not.toHaveAttribute('aria-busy');
    await user.click(within(row).getByRole('button', { name: '接回對話' }));
    await waitFor(() =>
      expect(connection.client.call).toHaveBeenCalledWith('conversations.inUse', expect.anything()),
    );
    expect(row).toHaveAttribute('aria-busy', 'true');
    expect(resumeWorktree).not.toHaveBeenCalled();
    await act(async () => answer([]));
    expect(resumeWorktree).toHaveBeenCalledExactlyOnceWith(TAB, FIX, {});
    expect(row).not.toHaveAttribute('aria-busy');
  });

  it('cannot resume a worktree that has no conversation, and says why', async () => {
    seed({ rows: [COLLAB] });
    const { user } = await list();
    const row = within(rowOf('cm-work-12'));
    const resume = row.getByRole('button', { name: '接回對話' });
    expect(resume).toBeDisabled();
    expect(resume).toHaveAccessibleDescription('這個 worktree 還沒有對話');
    expect(resume.closest('[title]')).toHaveAttribute('title', '這個 worktree 還沒有對話');

    // Its name starts a new conversation there instead.
    await user.click(row.getByRole('button', { name: 'cm-work-12，開新對話' }));
    expect(openWorktreeChat).toHaveBeenCalledWith(TAB, COLLAB);
    expect(resumeWorktree).not.toHaveBeenCalled();
  });

  it('leads to the tab that is in the worktree, and offers nothing that would open another', async () => {
    seed({ rows: [FIX] });
    tabIn(FIX);
    const { user } = await list();
    const row = within(rowOf('fix-login'));
    expect(row.queryByRole('button', { name: '接回對話' })).toBeNull();
    expect(row.queryByRole('button', { name: '開新對話' })).toBeNull();

    await user.click(row.getByRole('button', { name: '前往分頁' }));
    expect(useTerminalStore.getState().active[SLOT]).toBe(OTHER);

    act(() => useTerminalStore.getState().activateTab(SLOT, TAB));
    await user.click(row.getByRole('button', { name: 'fix-login，前往分頁' }));
    expect(useTerminalStore.getState().active[SLOT]).toBe(OTHER);
  });

  it('only goes on in one an agent keeps for itself, and leaves it alone', async () => {
    seed({ rows: [CODEXS] });
    const { user } = await list();
    expect(statusOf('8f5e')).toBe('Codex 自己開的 · 乾淨');
    const row = within(rowOf('8f5e'));
    expect(row.queryByRole('button', { name: '開新對話' })).toBeNull();
    await user.click(row.getByRole('button', { name: '8f5e，接回對話' }));
    expect(resumeWorktree).toHaveBeenCalledExactlyOnceWith(TAB, CODEXS, {});

    await user.click(row.getByRole('button', { name: '更多動作' }));
    const items = await screen.findAllByRole('menuitem');
    expect(items.map((item) => item.textContent)).toEqual([
      '在終端機開啟',
      '複製路徑',
      '移除…Codex 自己開的，不能在這裡移除',
    ]);
    expect(items[2]).toHaveAttribute('aria-disabled', 'true');
  });

  it('starts nothing in a worktree whose name cannot go on a command line', async () => {
    const nested = worktree('team/fix', { session: null });
    seed({ rows: [nested] });
    await list();
    const row = within(rowOf('team/fix'));
    expect(row.queryByRole('button', { name: '開新對話' })).toBeNull();
    expect(row.getByRole('button', { name: 'team/fix' })).toBeDisabled();
    expect(row.getByRole('button', { name: '更多動作' })).toBeEnabled();
  });

  it('opens the worktree in a shell tab and in the editor, and copies its path', async () => {
    seed({ rows: [FIX] });
    const { user, connection, queryClient } = await list();
    const openInEditor = vi.spyOn(connection.host, 'openInEditor').mockResolvedValue();
    const copyText = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
    const more = within(rowOf('fix-login')).getByRole('button', { name: '更多動作' });
    const choose = async (name: string) => {
      await user.click(more);
      await user.click(await screen.findByRole('menuitem', { name }));
    };

    await choose('在終端機開啟');
    expect(openTerminalTab).toHaveBeenCalledWith(SLOT, 'shell', FIX.path);

    // The editor is asked on behalf of the tab's account, known a moment after the page draws.
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    await choose('用編輯器開啟');
    expect(openInEditor).toHaveBeenCalledWith(
      sampleInstance('work').instance.id,
      FIX.path,
      undefined,
    );

    await choose('複製路徑');
    expect(copyText).toHaveBeenCalledWith(FIX.path);
    expect(await screen.findByText('已複製')).toBeInTheDocument();
  });
});

describe('removing a worktree', () => {
  const remove = async (user: Awaited<ReturnType<typeof list>>['user'], name: string) => {
    await user.click(within(rowOf(name)).getByRole('button', { name: '更多動作' }));
    await user.click(await screen.findByRole('menuitem', { name: /移除…/ }));
  };

  it('removes a clean one at once', async () => {
    seed({ rows: [BENCH] });
    const { user } = await list();
    await remove(user, 'bench-cache');
    expect(removeWorktree).toHaveBeenCalledWith(TAB, BENCH, false);
    expect(screen.queryByRole('alertdialog', { name: /要移除/ })).toBeNull();
    expect(await screen.findByText('已移除 worktree bench-cache')).toBeInTheDocument();
  });

  it('asks first about one that holds work, with Cancel in hand, and says what is lost', async () => {
    seed({ rows: [FIX] });
    const { user } = await list();
    await remove(user, 'fix-login');
    expect(removeWorktree).not.toHaveBeenCalled();
    const dialog = await screen.findByRole('alertdialog', { name: '要移除「fix-login」嗎？' });
    expect(dialog).toHaveTextContent(
      '這個 worktree 還有 3 個沒有 commit 的變更、2 個新的 commit。移除後，檔案與分支 worktree-fix-login 都會刪除，無法復原。',
    );
    await waitFor(() => expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus());

    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    expect(removeWorktree).not.toHaveBeenCalled();

    await remove(user, 'fix-login');
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: '移除' }),
    );
    expect(removeWorktree).toHaveBeenCalledWith(TAB, FIX, true);
  });

  it.each([
    [
      { changes: 2, ahead: 0 },
      '這個 worktree 還有 2 個沒有 commit 的變更。移除後，檔案會刪除，無法復原。',
    ],
    [
      { changes: 0, ahead: 1 },
      '這個 worktree 還有 1 個新的 commit。移除後，檔案會刪除，無法復原。',
    ],
    [
      { changes: null, ahead: null },
      '這個 worktree 還有 無法確認的工作。移除後，檔案會刪除，無法復原。',
    ],
  ] as const)('keeps a branch that is not its own out of the warning (%j)', async (state, body) => {
    seed({ rows: [worktree('cm-work-12', { ...state, branch: 'cm/work/12' })] });
    const { user } = await list();
    await remove(user, 'cm-work-12');
    expect(await screen.findByRole('alertdialog')).toHaveTextContent(body);
  });

  it('cannot remove one that is in use, and says why', async () => {
    seed({ rows: [worktree('fix-login', { isBusy: true })] });
    const { user } = await list();
    await user.click(within(rowOf('fix-login')).getByRole('button', { name: '更多動作' }));
    const item = await screen.findByRole('menuitem', { name: /移除…/ });
    expect(item).toHaveAttribute('aria-disabled', 'true');
    expect(item).toHaveTextContent('有分頁或程式正在使用，不能移除');
    await user.click(item);
    expect(removeWorktree).not.toHaveBeenCalled();
    expect(screen.queryByRole('alertdialog', { name: /要移除/ })).toBeNull();
  });

  it.each([
    ['busy', '有程式正在使用 worktree bench-cache，沒有移除。'],
    ['locked', 'worktree bench-cache 被鎖定，可能有子代理或背景工作階段正在使用，沒有移除。'],
    ['dirty', 'worktree bench-cache 剛剛有了新的變更，沒有移除。'],
    ['refused', '無法移除 worktree bench-cache。'],
    ['failed', '無法移除 worktree bench-cache。'],
  ] as const)('tells a removal that ended in "%s"', async (reason, message) => {
    vi.mocked(removeWorktree).mockResolvedValueOnce({ ok: false, reason, isBranchDeleted: false });
    seed({ rows: [BENCH] });
    const { user } = await list();
    await remove(user, 'bench-cache');
    expect(await screen.findByText(message)).toBeInTheDocument();
  });

  it('counts one that was already gone as removed', async () => {
    vi.mocked(removeWorktree).mockResolvedValueOnce({
      ok: true,
      reason: 'gone',
      isBranchDeleted: false,
    });
    seed({ rows: [BENCH] });
    const { user } = await list();
    await remove(user, 'bench-cache');
    expect(await screen.findByText('已移除 worktree bench-cache')).toBeInTheDocument();
  });

  it('holds the row still while it is being removed', async () => {
    seed({ rows: [BENCH], removing: [BENCH.path] });
    await list();
    const row = rowOf('bench-cache');
    expect(row).toHaveAttribute('aria-busy', 'true');
    expect(within(row).getByRole('button', { name: /bench-cache/ })).toBeDisabled();
    expect(within(row).queryByRole('button', { name: '更多動作' })).toBeNull();
  });
});

describe('in a narrow card', () => {
  it('marks the list for its two-line rows and turns the actions into icons that say what they do', async () => {
    seed({ rows: [FIX] });
    const { user, container } = await list(true);
    expect(container.querySelector('.list')).toHaveAttribute('data-narrow', 'true');
    const resume = within(rowOf('fix-login')).getByRole('button', { name: '接回對話' });
    // An icon, with its name where a pointer or the keyboard finds it.
    expect(resume).not.toHaveTextContent('接回對話');
    await user.tab();
    await user.tab();
    expect(resume).toHaveFocus();
    expect(await screen.findByRole('tooltip')).toHaveTextContent('接回對話');
  });

  it('spells the actions out where there is room', async () => {
    seed({ rows: [FIX] });
    const { container } = await list(false);
    expect(container.querySelector('.list')).not.toHaveAttribute('data-narrow');
    expect(within(rowOf('fix-login')).getByRole('button', { name: '接回對話' })).toHaveTextContent(
      '接回對話',
    );
  });
});
