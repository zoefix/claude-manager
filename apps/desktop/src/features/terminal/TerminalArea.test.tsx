import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { getUiPreferences, setUiPreferences } from '@/app/uiPreferences';
import { INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import {
  type CloseAsk,
  type CloseOutcome,
  requestCloseOtherTabs,
  requestCloseTab,
  useCloseAsk,
} from '@/features/claudeChat/worktree/worktreeClose';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { TerminalArea } from './TerminalArea';
import { useTerminalStore } from './terminalStore';

const outcomes = vi.hoisted(() => ({ listeners: new Set<(outcome: unknown) => void>() }));

vi.mock('./TabContent', () => ({ TabContent: () => <div data-testid="content" /> }));
vi.mock('@/features/claudeChat/worktree/worktreeClose', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/worktree/worktreeClose')>()),
  requestCloseTab: vi.fn(),
  requestCloseOtherTabs: vi.fn(),
  useCloseAsk: vi.fn(() => null),
  onCloseOutcome: (listener: (outcome: unknown) => void) => {
    outcomes.listeners.add(listener);
    return () => outcomes.listeners.delete(listener);
  },
}));

const FOLDER = '/Users/me/Developer/app';
const view = sampleInstance('work');

function openTabs() {
  const store = useTerminalStore.getState();
  const first = store.openTab(1, 'claude', FOLDER);
  const second = store.openTab(1, 'shell', FOLDER);
  store.updateTab(first, { phase: 'ready' });
  store.updateTab(second, { phase: 'ready' });
  return { first, second };
}

afterEach(() => {
  vi.restoreAllMocks();
  setUiPreferences({ conversationsCollapsed: false, conversationsWidth: null });
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
  useTerminalStore.setState({ recentFolders: [] });
  toastQueue.clear();
  outcomes.listeners.clear();
  vi.mocked(requestCloseTab).mockClear();
  vi.mocked(requestCloseOtherTabs).mockClear();
  vi.mocked(useCloseAsk).mockImplementation(() => null);
});

describe('a tab that asks before it closes', () => {
  const ASK: CloseAsk = {
    tabId: 'tab-x',
    name: 'fix-login',
    branch: 'worktree-fix-login',
    changes: 3,
    ahead: 0,
    isChecking: false,
  };

  it('asks in the account’s own card, once', async () => {
    openTabs();
    vi.mocked(useCloseAsk).mockImplementation((slot) => (slot === 1 ? ASK : null));
    const { unmount } = renderWithProviders(<TerminalArea view={view} />);
    const dialog = await screen.findByRole('alertdialog', { name: '關閉「fix-login」' });
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1);
    expect(
      within(dialog).getByText('這個 worktree 還有 3 個沒有 commit 的變更。'),
    ).toBeInTheDocument();
    unmount();
  });

  it('is not asked in another account’s card', async () => {
    openTabs();
    vi.mocked(useCloseAsk).mockImplementation((slot) => (slot === 2 ? ASK : null));
    const { unmount } = renderWithProviders(<TerminalArea view={view} />);
    await screen.findByRole('row', { name: /^新對話/ });
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });
});

describe('what became of a closed tab’s worktree', () => {
  it('is told as a notification, also when no tab is left', async () => {
    const { unmount } = renderWithProviders(<TerminalArea view={view} />);
    await waitFor(() => expect(outcomes.listeners.size).toBe(1));
    const outcome: CloseOutcome = { kind: 'kept', name: 'fix-login', reason: '' };
    act(() => {
      for (const listener of [...outcomes.listeners]) listener(outcome);
    });
    expect(
      await screen.findByText('已保留 worktree fix-login，可以從 Worktree 清單接回。'),
    ).toBeInTheDocument();
    unmount();
  });
});

describe('the card’s bar', () => {
  it('names the conversation and where it works, then its tools in a group of their own', async () => {
    const first = useTerminalStore.getState().openTab(1, 'claude', FOLDER, { chat: true });
    useTerminalStore.getState().updateTab(first, { phase: 'ready' });
    const running = { id: 'task', state: 'running' } as BackgroundTask;
    useChatStore.setState({
      chats: {
        [first]: {
          ...INITIAL_CHAT,
          phase: 'active',
          pane: 'chat',
          title: '修正登入錯誤',
          tasks: [running, { ...running, id: 'other' }],
        },
      },
    });
    const { unmount } = renderWithProviders(<TerminalArea view={view} />);
    const title = await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    const heading = title.parentElement as HTMLElement;
    expect(heading).toHaveClass('heading');
    expect(within(heading).getByText('app')).toHaveClass('placeName');
    const tasks = screen.getByRole('button', { name: '背景任務，2 個進行中' });
    const trailing = tasks.closest('.trailing') as HTMLElement;
    expect(trailing).not.toBeNull();
    expect(trailing).toContainElement(screen.getByRole('radiogroup', { name: '顯示方式' }));
    expect(trailing).not.toContainElement(heading);
    expect(heading.parentElement).toBe(trailing.parentElement);
    expect(
      heading.compareDocumentPosition(trailing) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    unmount();
  });
});

describe('the conversation list', () => {
  it('lists the account’s conversations and shows the one picked, named in the bar', async () => {
    const { first, second } = openTabs();
    useChatStore.setState({
      chats: { [first]: { ...INITIAL_CHAT, phase: 'active', title: '修正登入錯誤' } },
    });
    const { user, unmount } = renderWithProviders(<TerminalArea view={view} />);
    const list = await screen.findByRole('treegrid', { name: '對話列表' });
    const rows = within(list).getAllByRole('row');
    // The folder they work in, and under it the two of them in the order they were opened.
    expect(rows.map((row) => row.getAttribute('aria-label'))).toEqual([
      'app，2 段對話',
      '修正登入錯誤，執行中',
      'Shell，app',
    ]);
    // The newest opened is on screen; picking another puts it there.
    expect(useTerminalStore.getState().active[1]).toBe(second);
    await user.click(within(rows[1] as HTMLElement).getByText('修正登入錯誤'));
    expect(useTerminalStore.getState().active[1]).toBe(first);
    expect(screen.getByRole('heading', { level: 2, name: '修正登入錯誤' })).toBeInTheDocument();
    unmount();
  });

  it('hides from the bar, remembers that, and comes back', async () => {
    openTabs();
    const { user, unmount } = renderWithProviders(<TerminalArea view={view} />);
    await user.click(await screen.findByRole('button', { name: '隱藏對話列表' }));
    expect(screen.queryByRole('treegrid')).toBeNull();
    expect(getUiPreferences().conversationsCollapsed).toBe(true);
    // With the list away, a new conversation is still one press off.
    expect(screen.getByRole('button', { name: '新增對話或 Shell' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '顯示對話列表' }));
    expect(await screen.findByRole('treegrid', { name: '對話列表' })).toBeInTheDocument();
    expect(getUiPreferences().conversationsCollapsed).toBe(false);
    unmount();
  });

  it('says on the hidden list’s button that another conversation waits for an answer', async () => {
    const { first } = openTabs();
    setUiPreferences({ conversationsCollapsed: true });
    useChatStore.setState({
      chats: {
        [first]: {
          ...INITIAL_CHAT,
          phase: 'active',
          attention: { kind: 'dialog', text: 'Allow?' } as never,
        },
      },
    });
    const { unmount } = renderWithProviders(<TerminalArea view={view} />);
    expect(
      await screen.findByRole('button', { name: '顯示對話列表，有對話等你回答' }),
    ).toBeInTheDocument();
    unmount();
  });

  it('floats over a narrow card, and a pick or Escape puts it away', async () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(520);
    const { first } = openTabs();
    const { user, unmount } = renderWithProviders(<TerminalArea view={view} />);
    // Narrow, it starts out of the way whatever was remembered.
    const show = await screen.findByRole('button', { name: '顯示對話列表' });
    expect(screen.queryByRole('treegrid')).toBeNull();
    await user.click(show);
    const list = await screen.findByRole('treegrid', { name: '對話列表' });
    await user.click(within(list).getByRole('row', { name: /^新對話/ }));
    expect(useTerminalStore.getState().active[1]).toBe(first);
    expect(screen.queryByRole('treegrid')).toBeNull();
    await user.click(screen.getByRole('button', { name: '顯示對話列表' }));
    await screen.findByRole('treegrid');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('treegrid')).toBeNull();
    unmount();
  });
});
