import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { chatHostOf, holdChatHost } from '@/features/terminal/chatHosts';
import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHost } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { removeWorktree } from './worktreeActions';
import {
  answerClose,
  CLOSE_ASK_DELAY_MS,
  type CloseOutcome,
  onCloseOutcome,
  requestCloseTab,
  requestCloseTabs,
  useCloseAsk,
} from './worktreeClose';
import type { SessionWorktree } from './worktreeModel';
import { CLOSE_CHECK_TIMEOUT_MS } from './worktreeRequests';
import {
  openChatTab,
  openReadyChat,
  type PlayedBridge,
  playBridge,
  row,
  sessionWorktree,
  settled,
  worktreePath,
} from './worktreeTestBridge';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => '',
}));

const terminal = () => useTerminalStore.getState();
const tabIds = (slot = 1) => terminal().order[slot] ?? [];
const outcomes: CloseOutcome[] = [];
let stopListening = () => {};
const listen = () => {
  stopListening = onCloseOutcome((outcome) => outcomes.push(outcome));
};
const ask = (slot = 1) => renderHook(() => useCloseAsk(slot)).result.current;

const DIRTY = { changes: 3, insertions: 42, deletions: 7, ahead: 2 };
const status = (worktree: SessionWorktree | null, path = worktree?.path ?? '/x') => ({
  type: 'worktree_status',
  path,
  worktree,
});
const removed = (ok: boolean, reason = '', isBranchDeleted = ok) => ({
  type: 'worktree_removed',
  ok,
  reason,
  isBranchDeleted,
});

/** A tab whose session is in the managed worktree `name`. */
async function openInWorktree(name = 'fix-login', over: Partial<SessionWorktree> = {}) {
  const opened = await openReadyChat();
  useChatStore.getState().setWorktree(opened.tabId, sessionWorktree(name, over));
  return opened;
}

/** Asks to close, and has the bridge say what the worktree holds. */
async function closeWith(tabId: string, bridge: PlayedBridge, found: SessionWorktree | null) {
  requestCloseTab(tabId);
  return bridge.answer('worktree_status', status(found, worktreePath('fix-login')));
}

afterEach(async () => {
  vi.useRealTimers();
  stopListening();
  for (const id of Object.keys(terminal().tabs)) forgetChat(id);
  terminal().closeAll();
  await settled();
  // Whatever ended while nobody listened is not the next test's news.
  onCloseOutcome(() => {})();
  outcomes.length = 0;
});

describe('closing a tab that needs no question', () => {
  it('closes a tab that is in no worktree, without asking the bridge', async () => {
    const { tabId, bridge } = await openReadyChat();
    requestCloseTab(tabId);
    await settled();
    expect(tabIds()).toEqual([]);
    expect(bridge.sent('worktree_status')).toEqual([]);
    expect(bridge.close).toHaveBeenCalled();
  });

  it('closes, and keeps, a worktree the CLI does not manage', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree('hotfix', {
      path: '/trees/hotfix',
      isManaged: false,
    });
    requestCloseTab(tabId);
    await settled();
    expect(tabIds()).toEqual([]);
    expect(bridge.sent('worktree_status')).toEqual([]);
    expect(bridge.sent('worktree_remove')).toEqual([]);
    expect(outcomes).toEqual([]);
  });

  it('closes a tab whose session is not running, whatever worktree it was in', async () => {
    for (const phase of ['connecting', 'starting', 'exited', 'failed'] as const) {
      const { tabId, bridge } = await openInWorktree('fix-login', DIRTY);
      terminal().updateTab(tabId, { phase });
      requestCloseTab(tabId);
      await settled();
      expect(tabIds(), phase).toEqual([]);
      expect(bridge.sent('worktree_status'), phase).toEqual([]);
    }
  });

  it('closes a tab whose chat view is not up', async () => {
    const tabId = openChatTab();
    playBridge(tabId);
    useChatStore.getState().setWorktree(tabId, sessionWorktree('fix-login', DIRTY));
    requestCloseTab(tabId);
    await settled();
    expect(tabIds()).toEqual([]);
  });

  it('gives one the phone started back to it, still running, its worktree as it is', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    const host = chatHostOf(tabId);
    if (!host) throw new Error('no host');
    const taken: ChatHost = {
      ...host,
      terminal: { state: { kind: 'running' } } as ChatHost['terminal'],
      record: { v: 1, tab: { id: tabId, order: 0, title: 'app' }, origin: 'phone' },
    };
    holdChatHost(tabId, taken, bridge.client as never);
    requestCloseTab(tabId);
    await settled();
    expect(tabIds()).toEqual([]);
    expect(bridge.sent('worktree_status')).toEqual([]);
    expect(bridge.sent('worktree_remove')).toEqual([]);
    expect(bridge.client.sent('chatHost.update').at(-1)).toMatchObject({
      record: { madeFor: 'phone' },
    });
    expect(bridge.close).not.toHaveBeenCalled();
    expect(outcomes).toEqual([]);
  });

  it('closes one that goes on in a terminal, whose worktree it still needs', async () => {
    const { tabId, bridge } = await openInWorktree('fix-login', DIRTY);
    const session = useChatStore.getState().chats[tabId]?.sessionId ?? '';
    const beside = terminal().openTab(1, 'shell', '/work/app', {
      continues: { provider: 'codex', session, folder: worktreePath('fix-login') },
    });
    requestCloseTab(tabId);
    await settled();
    expect(tabIds()).toEqual([beside]);
    expect(bridge.sent('worktree_status')).toEqual([]);
    expect(bridge.sent('worktree_remove')).toEqual([]);
  });

  it('closes a plain shell tab, and does nothing for a tab that is gone', async () => {
    const shell = terminal().openTab(1, 'shell', '/work/app');
    requestCloseTab(shell);
    requestCloseTab('tab-nowhere');
    await settled();
    expect(tabIds()).toEqual([]);
  });
});

describe('closing a tab whose worktree holds nothing', () => {
  it('closes the tab, then removes the worktree and its branch through the tab’s own bridge', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    const asked = await closeWith(tabId, bridge, sessionWorktree('fix-login'));
    expect(asked.path).toBe(worktreePath('fix-login'));
    expect(tabIds()).toEqual([]);
    expect(ask()).toBeNull();
    // The bridge stays open for the removal, which waits for the tab's `claude` to be gone.
    expect(bridge.close).not.toHaveBeenCalled();
    expect(bridge.waiting('worktree_remove')).toMatchObject([
      { path: worktreePath('fix-login'), force: false, wait: true },
    ]);
    expect(outcomes).toEqual([]);
    await bridge.answer('worktree_remove', removed(true));
    expect(bridge.close).toHaveBeenCalledTimes(1);
    expect(outcomes).toEqual([{ kind: 'removed', name: 'fix-login', reason: '' }]);
  });

  it('says why when the removal did not happen after all', async () => {
    listen();
    for (const reason of ['busy', 'locked', 'dirty', 'refused', 'failed'] as const) {
      const { tabId, bridge } = await openInWorktree();
      await closeWith(tabId, bridge, sessionWorktree('fix-login'));
      await bridge.answer('worktree_remove', removed(false, reason));
      expect(outcomes.at(-1), reason).toEqual({ kind: 'failed', name: 'fix-login', reason });
      expect(bridge.close).toHaveBeenCalled();
    }
  });

  it('counts a worktree that was already gone as removed', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    await closeWith(tabId, bridge, sessionWorktree('fix-login'));
    await bridge.answer('worktree_remove', removed(true, 'gone', false));
    expect(outcomes).toEqual([{ kind: 'removed', name: 'fix-login', reason: 'gone' }]);
  });

  it('gives up on a bridge that never answers after 90 s, and closes it', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    vi.useFakeTimers();
    await closeWith(tabId, bridge, sessionWorktree('fix-login'));
    await vi.advanceTimersByTimeAsync(89_000);
    expect(bridge.close).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1000);
    expect(bridge.close).toHaveBeenCalled();
    expect(outcomes).toEqual([{ kind: 'failed', name: 'fix-login', reason: 'failed' }]);
  });

  it('just closes when the worktree is no longer there, or is not a managed one after all', async () => {
    listen();
    const gone = await openInWorktree();
    await closeWith(gone.tabId, gone.bridge, null);
    const unmanaged = await openInWorktree();
    await closeWith(
      unmanaged.tabId,
      unmanaged.bridge,
      sessionWorktree('fix-login', { isManaged: false }),
    );
    expect(tabIds()).toEqual([]);
    expect(gone.bridge.sent('worktree_remove')).toEqual([]);
    expect(unmanaged.bridge.sent('worktree_remove')).toEqual([]);
    expect(outcomes).toEqual([]);
  });

  it('waits behind a list that is still being read, so the bridge never gets a third command', async () => {
    const { tabId, bridge } = await openInWorktree();
    void removeWorktree(tabId, row('other'), false);
    await bridge.answer('worktree_remove', removed(true));
    // The list is being read again, with detail, when the tab is closed.
    expect(bridge.waiting('list_worktrees')).toHaveLength(1);
    await closeWith(tabId, bridge, sessionWorktree('fix-login'));
    expect(tabIds()).toEqual([]);
    expect(bridge.waiting('worktree_remove')).toHaveLength(1);
    expect(bridge.close).not.toHaveBeenCalled();
  });
});

describe('closing a tab whose worktree holds work', () => {
  it('asks, with the tab still open and running', async () => {
    const { tabId, bridge } = await openInWorktree();
    await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
    expect(tabIds()).toEqual([tabId]);
    expect(ask()).toMatchObject({
      tabId,
      name: 'fix-login',
      branch: 'worktree-fix-login',
      changes: 3,
      ahead: 2,
    });
    expect(bridge.close).not.toHaveBeenCalled();
    expect(bridge.sent('worktree_remove')).toEqual([]);
  });

  it('asks for commits alone, and for changes alone', async () => {
    const commits = await openInWorktree();
    await closeWith(commits.tabId, commits.bridge, sessionWorktree('fix-login', { ahead: 1 }));
    expect(ask()).toMatchObject({ tabId: commits.tabId, changes: 0, ahead: 1 });
    answerClose(commits.tabId, 'cancel');
    const changes = await openInWorktree();
    await closeWith(changes.tabId, changes.bridge, sessionWorktree('fix-login', { changes: 2 }));
    expect(ask()).toMatchObject({ tabId: changes.tabId, changes: 2, ahead: 0 });
  });

  it('keeps the worktree and closes the tab on “keep”', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
    answerClose(tabId, 'keep');
    await settled();
    expect(tabIds()).toEqual([]);
    expect(ask()).toBeNull();
    expect(bridge.sent('worktree_remove')).toEqual([]);
    expect(outcomes).toEqual([{ kind: 'kept', name: 'fix-login', reason: '' }]);
    // The bridge outlives the tab to take off the lock the tab's `claude` leaves when hung up.
    expect(bridge.waiting('worktree_release')).toMatchObject([
      { path: worktreePath('fix-login'), wait: true },
    ]);
    expect(bridge.close).not.toHaveBeenCalled();
    await bridge.answer('worktree_release', { type: 'worktree_released', ok: true });
    expect(bridge.close).toHaveBeenCalledTimes(1);
    expect(outcomes).toEqual([{ kind: 'kept', name: 'fix-login', reason: '' }]);
  });

  it('keeps the worktree whatever the release answers, and closes the bridge after it', async () => {
    listen();
    for (const answer of [
      { type: 'worktree_released', ok: false },
      { type: 'worktree_failed' },
      { type: 'worktree_removed', ok: true, reason: '', isBranchDeleted: true },
    ]) {
      const { tabId, bridge } = await openInWorktree();
      await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
      answerClose(tabId, 'keep');
      await bridge.answer('worktree_release', answer);
      expect(bridge.close, answer.type).toHaveBeenCalledTimes(1);
      expect(bridge.sent('worktree_remove')).toEqual([]);
    }
    expect(outcomes).toEqual(Array(3).fill({ kind: 'kept', name: 'fix-login', reason: '' }));
  });

  it('closes the bridge of a kept worktree that never says it let go, after 90 s', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    vi.useFakeTimers();
    await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
    answerClose(tabId, 'keep');
    await vi.advanceTimersByTimeAsync(89_000);
    expect(bridge.close).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1000);
    expect(bridge.close).toHaveBeenCalledTimes(1);
    expect(outcomes).toEqual([{ kind: 'kept', name: 'fix-login', reason: '' }]);
  });

  it('closes the tab and removes the worktree with force on “remove”', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
    answerClose(tabId, 'remove');
    await settled();
    expect(tabIds()).toEqual([]);
    expect(bridge.waiting('worktree_remove')).toMatchObject([
      { path: worktreePath('fix-login'), force: true, wait: true },
    ]);
    expect(bridge.close).not.toHaveBeenCalled();
    await bridge.answer('worktree_remove', removed(true));
    expect(bridge.close).toHaveBeenCalledTimes(1);
    expect(outcomes).toEqual([{ kind: 'removed', name: 'fix-login', reason: '' }]);
  });

  it('leaves everything as it was on “cancel”, and can be asked again', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
    answerClose(tabId, 'cancel');
    expect(ask()).toBeNull();
    expect(tabIds()).toEqual([tabId]);
    expect(bridge.close).not.toHaveBeenCalled();
    expect(outcomes).toEqual([]);
    await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
    expect(ask()).toMatchObject({ tabId });
  });

  it('ignores a second request for a tab it is already asking about', async () => {
    const { tabId, bridge } = await openInWorktree();
    requestCloseTab(tabId);
    requestCloseTab(tabId);
    expect(bridge.sent('worktree_status')).toHaveLength(1);
    await bridge.answer('worktree_status', status(sessionWorktree('fix-login', DIRTY)));
    requestCloseTab(tabId);
    await settled();
    expect(bridge.sent('worktree_status')).toHaveLength(1);
    expect(tabIds()).toEqual([tabId]);
  });

  it('does nothing for an answer nobody was asked for', async () => {
    const { tabId } = await openInWorktree();
    answerClose(tabId, 'remove');
    answerClose(tabId, 'keep');
    await settled();
    expect(tabIds()).toEqual([tabId]);
  });
});

describe('closing a tab whose worktree could not be looked at', () => {
  it('asks, saying it could not check, when the bridge cannot say', async () => {
    const { tabId, bridge } = await openInWorktree('fix-login', DIRTY);
    requestCloseTab(tabId);
    await bridge.answer('worktree_status', { type: 'worktree_failed' });
    expect(ask()).toMatchObject({
      tabId,
      name: 'fix-login',
      branch: 'worktree-fix-login',
      changes: null,
      ahead: null,
    });
    expect(tabIds()).toEqual([tabId]);
  });

  it('asks while git still counts on a slow folder, and puts in what it finds', async () => {
    const { tabId, bridge } = await openInWorktree();
    vi.useFakeTimers();
    requestCloseTab(tabId);
    expect(bridge.waiting('worktree_status')).toMatchObject([{ detail: true }]);
    await vi.advanceTimersByTimeAsync(CLOSE_ASK_DELAY_MS - 1);
    expect(ask()).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(ask()).toMatchObject({
      tabId,
      name: 'fix-login',
      changes: null,
      ahead: null,
      isChecking: true,
    });
    await bridge.answer('worktree_status', status(sessionWorktree('fix-login', DIRTY)));
    expect(ask()).toMatchObject({ tabId, changes: 3, ahead: 2, isChecking: false });
    expect(tabIds()).toEqual([tabId]);
  });

  it('asks with what it could not check after half a minute without an answer', async () => {
    const { tabId } = await openInWorktree();
    vi.useFakeTimers();
    requestCloseTab(tabId);
    await vi.advanceTimersByTimeAsync(CLOSE_CHECK_TIMEOUT_MS - 1);
    expect(ask()).toMatchObject({ tabId, isChecking: true });
    await vi.advanceTimersByTimeAsync(1);
    expect(ask()).toMatchObject({ tabId, changes: null, ahead: null, isChecking: false });
    expect(tabIds()).toEqual([tabId]);
  });

  it('removes a clean worktree with the tab, though its question already showed', async () => {
    const { tabId, bridge } = await openInWorktree();
    vi.useFakeTimers();
    requestCloseTab(tabId);
    await vi.advanceTimersByTimeAsync(CLOSE_ASK_DELAY_MS);
    expect(ask()).toMatchObject({ isChecking: true });
    await bridge.answer('worktree_status', status(sessionWorktree('fix-login')));
    expect(ask()).toBeNull();
    expect(tabIds()).toEqual([]);
    expect(bridge.waiting('worktree_remove')).toMatchObject([{ force: false, wait: true }]);
  });

  it('takes the person’s answer while git still counts; what git finds later changes nothing', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    vi.useFakeTimers();
    requestCloseTab(tabId);
    await vi.advanceTimersByTimeAsync(CLOSE_ASK_DELAY_MS);
    answerClose(tabId, 'keep');
    await settled();
    expect(tabIds()).toEqual([]);
    expect(ask()).toBeNull();
    // The CLI's lock is still let go of: the release does not wait behind the count.
    expect(bridge.waiting('worktree_release')).toMatchObject([
      { path: worktreePath('fix-login'), wait: true },
    ]);
    await bridge.answer('worktree_status', status(sessionWorktree('fix-login')));
    expect(bridge.sent('worktree_remove')).toEqual([]);
    expect(ask()).toBeNull();
    expect(outcomes).toEqual([{ kind: 'kept', name: 'fix-login', reason: '' }]);
  });

  it('asks about a worktree the session is only known by its directory to be in, and frees its lock', async () => {
    listen();
    const guessed = {
      branch: null,
      isGuessed: true,
      changes: null,
      insertions: null,
      deletions: null,
      ahead: null,
    } as const;
    const { tabId, bridge } = await openInWorktree('big-check', guessed);
    requestCloseTab(tabId);
    await bridge.answer('worktree_status', { type: 'worktree_failed' });
    expect(ask()).toMatchObject({ tabId, name: 'big-check', branch: null, changes: null });
    answerClose(tabId, 'keep');
    await settled();
    expect(tabIds()).toEqual([]);
    expect(bridge.waiting('worktree_release')).toMatchObject([
      { path: worktreePath('big-check'), wait: true },
    ]);
  });

  it('asks when git could count only part of it and found nothing there', async () => {
    const { tabId, bridge } = await openInWorktree();
    await closeWith(tabId, bridge, sessionWorktree('fix-login', { changes: 0, ahead: null }));
    expect(ask()).toMatchObject({ tabId, changes: 0, ahead: null });
  });

  it('removes with force once the person says so, and reports a removal that failed', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree();
    requestCloseTab(tabId);
    await bridge.answer('worktree_status', { type: 'worktree_failed' });
    answerClose(tabId, 'remove');
    await settled();
    expect(bridge.waiting('worktree_remove')).toMatchObject([{ force: true, wait: true }]);
    await bridge.answer('worktree_remove', { type: 'worktree_failed' });
    expect(outcomes).toEqual([{ kind: 'failed', name: 'fix-login', reason: 'failed' }]);
    expect(bridge.close).toHaveBeenCalled();
  });
});

describe('a session that ends while its tab is being closed', () => {
  it('closes the tab without a question when it ends during the look', async () => {
    listen();
    const { tabId, bridge } = await openInWorktree('fix-login', DIRTY);
    requestCloseTab(tabId);
    terminal().updateTab(tabId, { phase: 'exited', exitCode: 0 });
    bridge.end();
    await settled();
    expect(tabIds()).toEqual([]);
    expect(ask()).toBeNull();
    expect(outcomes).toEqual([]);
  });

  it('withdraws a question that was waiting, and leaves the ended tab as it is', async () => {
    const { tabId, bridge } = await openInWorktree();
    await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
    const { result } = renderHook(() => useCloseAsk(1));
    expect(result.current).not.toBeNull();
    act(() => {
      terminal().updateTab(tabId, { phase: 'exited', exitCode: 0 });
      bridge.end();
    });
    expect(result.current).toBeNull();
    expect(tabIds()).toEqual([tabId]);
  });

  it('withdraws the question when the tab is closed some other way', async () => {
    const { tabId, bridge } = await openInWorktree();
    await closeWith(tabId, bridge, sessionWorktree('fix-login', DIRTY));
    closeTab(tabId);
    await settled();
    expect(ask()).toBeNull();
    expect(bridge.sent('worktree_remove')).toEqual([]);
  });

  it('does not close a tab twice when it went away during the look', async () => {
    const { tabId, bridge } = await openInWorktree();
    requestCloseTab(tabId);
    closeTab(tabId);
    await settled();
    await bridge.answer('worktree_status', status(sessionWorktree('fix-login', DIRTY)));
    expect(ask()).toBeNull();
  });
});

describe('closing several tabs', () => {
  it('closes them, and queues the ones that must ask in the order given', async () => {
    const plain = await openReadyChat();
    const first = await openInWorktree('one');
    const kept = await openReadyChat();
    const clean = await openInWorktree('clean');
    const second = await openInWorktree('two');
    requestCloseTabs([plain, first, clean, second].map(({ tabId }) => tabId));
    await settled();
    expect(tabIds()).not.toContain(plain.tabId);
    // Each tab's own bridge looks at once; however the answers come, the questions keep order.
    await second.bridge.answer('worktree_status', status(sessionWorktree('two', { ahead: 1 })));
    await clean.bridge.answer('worktree_status', status(sessionWorktree('clean')));
    await first.bridge.answer('worktree_status', status(sessionWorktree('one', DIRTY)));
    expect(tabIds()).toEqual([first.tabId, kept.tabId, second.tabId]);
    expect(clean.bridge.waiting('worktree_remove')).toMatchObject([{ force: false, wait: true }]);

    const { result } = renderHook(() => useCloseAsk(1));
    expect(result.current).toMatchObject({ tabId: first.tabId, name: 'one' });
    act(() => answerClose(first.tabId, 'keep'));
    expect(result.current).toMatchObject({ tabId: second.tabId, name: 'two' });
    act(() => answerClose(second.tabId, 'cancel'));
    expect(result.current).toBeNull();
    await settled();
    expect(tabIds()).toEqual([kept.tabId, second.tabId]);
  });

  it('moves the screen once, never to one that is about to close too', async () => {
    const kept = await openReadyChat();
    const clean = await openInWorktree('clean');
    const shown = await openReadyChat();
    const screens: (string | null | undefined)[] = [];
    const stop = useTerminalStore.subscribe((state, previous) => {
      if (state.active[1] !== previous.active[1]) screens.push(state.active[1]);
    });
    requestCloseTabs([shown.tabId, clean.tabId]);
    expect(tabIds()).toEqual([kept.tabId, clean.tabId]);
    await clean.bridge.answer('worktree_status', status(sessionWorktree('clean')));
    await settled();
    stop();
    expect(tabIds()).toEqual([kept.tabId]);
    expect(screens).toEqual([kept.tabId]);
  });

  it('goes past one asked to close a moment before, while git still looks at its worktree', async () => {
    const kept = await openReadyChat();
    const clean = await openInWorktree('clean');
    const shown = await openReadyChat();
    requestCloseTab(clean.tabId);
    requestCloseTab(shown.tabId);
    expect(tabIds()).toEqual([kept.tabId, clean.tabId]);
    // Last on screen before it was the one that is going.
    expect(terminal().active[1]).toBe(kept.tabId);
    await clean.bridge.answer('worktree_status', status(sessionWorktree('clean')));
    expect(tabIds()).toEqual([kept.tabId]);
  });

  it('asks each account in its own window area', async () => {
    const mine = await openInWorktree('one');
    const theirs = terminal().openTab(2, 'claude', '/work/app', { chat: true });
    terminal().updateTab(theirs, { phase: 'ready' });
    const bridge = playBridge(theirs);
    await bridge.hello();
    await bridge.answer('repo_info', { type: 'worktree_failed' });
    await bridge.answer('list_worktrees', { type: 'worktree_failed' });
    useChatStore.getState().setWorktree(theirs, sessionWorktree('two'));
    await closeWith(mine.tabId, mine.bridge, sessionWorktree('one', DIRTY));
    requestCloseTab(theirs);
    await bridge.answer('worktree_status', status(sessionWorktree('two', DIRTY)));
    expect(ask(1)).toMatchObject({ tabId: mine.tabId });
    expect(ask(2)).toMatchObject({ tabId: theirs });
    expect(ask(3)).toBeNull();
  });
});

describe('how a close ended', () => {
  it('waits for someone to listen, the latest twenty at most', async () => {
    for (let index = 0; index < 22; index += 1) {
      const { tabId, bridge } = await openInWorktree(`w${index}`);
      requestCloseTab(tabId);
      await bridge.answer('worktree_status', status(sessionWorktree(`w${index}`, DIRTY)));
      answerClose(tabId, 'keep');
    }
    listen();
    expect(outcomes).toHaveLength(20);
    expect(outcomes[0]).toEqual({ kind: 'kept', name: 'w2', reason: '' });
    expect(outcomes.at(-1)).toEqual({ kind: 'kept', name: 'w21', reason: '' });
  });

  it('is told to every listener once, and to none that stopped listening', async () => {
    const heard: string[] = [];
    const stop = onCloseOutcome((outcome) => heard.push(`a:${outcome.name}`));
    const stopOther = onCloseOutcome((outcome) => heard.push(`b:${outcome.name}`));
    const one = await openInWorktree('one');
    await closeWith(one.tabId, one.bridge, sessionWorktree('one', DIRTY));
    answerClose(one.tabId, 'keep');
    stop();
    const two = await openInWorktree('two');
    await closeWith(two.tabId, two.bridge, sessionWorktree('two', DIRTY));
    answerClose(two.tabId, 'keep');
    stopOther();
    expect(heard).toEqual(['a:one', 'b:one', 'b:two']);
  });
});
