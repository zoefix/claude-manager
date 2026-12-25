import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { patchChat, showChat } from '../chatTestKit';
import { setDraftText } from '../draft/draftStore';
import {
  addToIgnore,
  dismissLaunchError,
  focusWorktreeName,
  openWorktreeChat,
  openWorktreeTab,
  REPO_RETRY_MS,
  refreshRepo,
  refreshSessionWorktree,
  refreshWorktrees,
  removeWorktree,
  resumeWorktree,
  setEmptySegment,
  setWorktreeBase,
  setWorktreeName,
  setWorktreeSwitch,
  showWorktreeList,
  skipIgnore,
} from './worktreeActions';
import { isSwitchRemembered, useWorktreePrefs, wasAskedToIgnore } from './worktreePrefs';
import { hasPickedBase, useWorktreeStore } from './worktreeStore';
import {
  openChatTab,
  openReadyChat,
  playBridge,
  REPO,
  ROOT,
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

/** The session a worktree's row names: another than the one the tab under test holds. */
const ROW_SESSION = '22222222-2222-4333-8444-555555555555';

const terminal = () => useTerminalStore.getState();
const worktrees = (tabId: string) => {
  const found = useWorktreeStore.getState().tabs[tabId];
  if (!found) throw new Error('no worktree state');
  return found;
};
const chat = (tabId: string) => useChatStore.getState().chats[tabId];
const tabIds = () => terminal().order[1] ?? [];
const LIST = { type: 'worktree_list', isPartial: false };

afterEach(async () => {
  vi.useRealTimers();
  for (const id of Object.keys(terminal().tabs)) forgetChat(id);
  for (const id of Object.keys(useWorktreeStore.getState().tabs)) forgetChat(id);
  terminal().closeAll();
  useWorktreePrefs.setState({ folders: {}, askedRoots: [] });
  await settled();
});

describe('reading the repository', () => {
  it('asks for the repository and its worktrees as soon as the plugin is up', async () => {
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    expect(bridge.sent('repo_info')).toEqual([]);
    await bridge.hello();
    expect(bridge.sent('repo_info')).toHaveLength(1);
    expect(bridge.sent('list_worktrees')).toMatchObject([{ detail: false }]);
    expect(worktrees(tabId)).toMatchObject({ repoState: 'loading', listState: 'loading' });
  });

  it('keeps what the bridge answered', async () => {
    const rows = [row('fix-login', { session: ROW_SESSION })];
    const { tabId } = await openReadyChat({}, rows);
    expect(worktrees(tabId)).toMatchObject({
      repo: REPO,
      repoState: 'ready',
      rows,
      listState: 'ready',
      isListPartial: false,
      hasDetail: false,
    });
  });

  it('asks again while the bridge cannot answer in time, and takes the answer then', async () => {
    vi.useFakeTimers();
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    await bridge.hello();
    await bridge.answer('repo_info', { type: 'worktree_failed' });
    expect(worktrees(tabId)).toMatchObject({ repo: null, repoState: 'loading' });
    expect(bridge.waiting('repo_info')).toEqual([]);
    await vi.advanceTimersByTimeAsync(REPO_RETRY_MS[0] ?? 0);
    await bridge.answer('repo_info', { type: 'repo_info', ...REPO });
    expect(worktrees(tabId)).toMatchObject({ repo: REPO, repoState: 'ready' });
  });

  it('says it could not read the repository only once every try is spent', async () => {
    vi.useFakeTimers();
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    await bridge.hello();
    const total = REPO_RETRY_MS.reduce((sum, delay) => sum + delay, 0);
    expect(total).toBeGreaterThanOrEqual(4 * 60_000);
    for (const delay of REPO_RETRY_MS) {
      await bridge.answer('repo_info', { type: 'worktree_failed' });
      expect(worktrees(tabId).repoState).toBe('loading');
      await vi.advanceTimersByTimeAsync(delay);
    }
    await bridge.answer('repo_info', { type: 'worktree_failed' });
    expect(worktrees(tabId)).toMatchObject({ repo: null, repoState: 'failed' });
    expect(bridge.sent('repo_info')).toHaveLength(REPO_RETRY_MS.length + 1);
  });

  it('asks at once when told to read again, and the earlier tries stop', async () => {
    vi.useFakeTimers();
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    await bridge.hello();
    await bridge.answer('list_worktrees', { ...LIST, worktrees: [] });
    await bridge.answer('repo_info', { type: 'worktree_failed' });
    refreshRepo(tabId);
    expect(bridge.waiting('repo_info')).toHaveLength(1);
    await bridge.answer('repo_info', { type: 'worktree_failed' });
    await vi.advanceTimersByTimeAsync(REPO_RETRY_MS[0] ?? 0);
    expect(bridge.sent('repo_info')).toHaveLength(3);
  });

  it('gives up on a list the bridge says nothing of in half a minute', async () => {
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    await bridge.hello();
    expect(worktrees(tabId).listState).toBe('loading');
    vi.useFakeTimers();
    refreshRepo(tabId);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(worktrees(tabId)).toMatchObject({ repoState: 'loading', listState: 'failed' });
  });

  it('keeps showing what it knew when a later reading fails', async () => {
    const { tabId, bridge } = await openReadyChat({}, [row('fix-login')]);
    refreshRepo(tabId);
    expect(worktrees(tabId)).toMatchObject({ repoState: 'ready', listState: 'ready' });
    await bridge.answer('repo_info', { type: 'worktree_failed' });
    await bridge.answer('list_worktrees', { type: 'worktree_failed' });
    expect(worktrees(tabId)).toMatchObject({ repo: REPO, repoState: 'ready', listState: 'ready' });
    expect(worktrees(tabId).rows).toHaveLength(1);
  });

  it('lists the newest activity first, those with none last, then by name', async () => {
    const { tabId, bridge } = await openReadyChat();
    refreshWorktrees(tabId, true);
    expect(bridge.waiting('list_worktrees')).toMatchObject([{ detail: true }]);
    await bridge.answer('list_worktrees', {
      ...LIST,
      isPartial: true,
      worktrees: [
        row('quiet-b'),
        row('older', { lastActiveAt: 1000, changes: 0, ahead: 0 }),
        row('quiet-a'),
        row('newer', { lastActiveAt: 2000, changes: 3, ahead: 1 }),
      ],
    });
    expect(worktrees(tabId).rows.map((listed) => listed.name)).toEqual([
      'newer',
      'older',
      'quiet-a',
      'quiet-b',
    ]);
    expect(worktrees(tabId)).toMatchObject({ hasDetail: true, isListPartial: true });
  });

  it('keeps each worktree’s counts when the list is read again without them', async () => {
    const { tabId, bridge } = await openReadyChat();
    refreshWorktrees(tabId, true);
    await bridge.answer('list_worktrees', {
      ...LIST,
      worktrees: [
        row('fix-login', { changes: 3, ahead: 2 }),
        row('gone', { changes: 1, ahead: 0 }),
      ],
    });
    refreshWorktrees(tabId);
    await bridge.answer('list_worktrees', { ...LIST, worktrees: [row('fix-login'), row('new')] });
    expect(worktrees(tabId).rows).toMatchObject([
      { name: 'fix-login', changes: 3, ahead: 2 },
      { name: 'new', changes: null, ahead: null },
    ]);
    expect(worktrees(tabId).hasDetail).toBe(true);
  });

  it('does not bring back the state of a tab that closed while the bridge was asked', async () => {
    const { tabId, bridge } = await openReadyChat();
    refreshWorktrees(tabId, true);
    forgetChat(tabId);
    await bridge.answer('list_worktrees', { ...LIST, worktrees: [row('fix-login')] });
    expect(useWorktreeStore.getState().tabs[tabId]).toBeUndefined();
  });
});

describe('the start row’s fields', () => {
  it('remember the switch for the tab’s folder at once, and clear what went wrong before', async () => {
    const { tabId } = await openReadyChat();
    useWorktreeStore
      .getState()
      .update(tabId, (state) => ({ ...state, launchError: { reason: 'x' } }));
    setWorktreeSwitch(tabId, true);
    expect(worktrees(tabId)).toMatchObject({ isOn: true, launchError: null });
    expect(isSwitchRemembered(ROOT)).toBe(true);
    setWorktreeSwitch(tabId, false);
    expect(worktrees(tabId).isOn).toBe(false);
    expect(isSwitchRemembered(ROOT)).toBe(false);
  });

  it('keep the name and the base for the tab only', async () => {
    const { tabId } = await openReadyChat();
    setWorktreeName(tabId, 'fix-login');
    setWorktreeBase(tabId, 'head');
    expect(worktrees(tabId)).toMatchObject({ name: 'fix-login', base: 'head' });
    expect(hasPickedBase(tabId)).toBe(true);
    expect(useWorktreePrefs.getState().folders).toEqual({});
    setWorktreeName(tabId, 'x'.repeat(1000));
    expect(worktrees(tabId).name).toHaveLength(256);
  });

  it('move the keyboard to the name, pick the list, and dismiss the error', async () => {
    const { tabId } = await openReadyChat();
    focusWorktreeName(tabId);
    focusWorktreeName(tabId);
    expect(worktrees(tabId).nameFocus).toBe(2);
    setEmptySegment(tabId, 'worktrees');
    expect(worktrees(tabId).segment).toBe('worktrees');
    useWorktreeStore
      .getState()
      .update(tabId, (state) => ({ ...state, launchError: { reason: 'x' } }));
    dismissLaunchError(tabId);
    expect(worktrees(tabId).launchError).toBeNull();
  });
});

describe('the ignore reminder’s answers', () => {
  const notIgnored = { ...REPO, isIgnored: false };

  it('has the bridge write the exclude file, and reads the repository again', async () => {
    const { tabId, bridge } = await openReadyChat({}, [], notIgnored);
    setWorktreeSwitch(tabId, true);
    expect(worktrees(tabId).needsIgnore).toBe(true);
    const added = addToIgnore(tabId);
    expect(worktrees(tabId).needsIgnore).toBe(false);
    expect(wasAskedToIgnore(ROOT)).toBe(true);
    await bridge.answer('worktree_ignore', { type: 'worktree_ignored', ok: true });
    await expect(added).resolves.toBe(true);
    await bridge.answer('repo_info', { type: 'repo_info', ...REPO });
    expect(worktrees(tabId).repo?.isIgnored).toBe(true);
  });

  it('says when the file could not be written, and does not ask again', async () => {
    const { tabId, bridge } = await openReadyChat({}, [], notIgnored);
    setWorktreeSwitch(tabId, true);
    const added = addToIgnore(tabId);
    await bridge.answer('worktree_ignore', { type: 'worktree_ignored', ok: false });
    await expect(added).resolves.toBe(false);
    await bridge.answer('repo_info', { type: 'repo_info', ...notIgnored });
    expect(worktrees(tabId)).toMatchObject({ needsIgnore: false, repo: { isIgnored: false } });
  });

  it('remembers “not now” for the repository without writing anything', async () => {
    const { tabId, bridge } = await openReadyChat({}, [], notIgnored);
    setWorktreeSwitch(tabId, true);
    skipIgnore(tabId);
    expect(worktrees(tabId).needsIgnore).toBe(false);
    expect(wasAskedToIgnore(ROOT)).toBe(true);
    expect(bridge.sent('worktree_ignore')).toEqual([]);
  });
});

describe('opening a worktree’s conversation', () => {
  it('resumes its latest session in a new tab of this folder, in place of an unused tab', async () => {
    const { tabId } = await openReadyChat();
    resumeWorktree(tabId, row('fix-login', { session: ROW_SESSION }));
    await settled();
    const [opened] = tabIds();
    expect(tabIds()).toHaveLength(1);
    expect(opened).not.toBe(tabId);
    expect(terminal().tabs[opened ?? '']).toMatchObject({
      kind: 'claude',
      cwd: ROOT,
      chat: true,
      resume: ROW_SESSION,
    });
    expect(terminal().tabs[opened ?? '']).not.toHaveProperty('worktree');
  });

  it('keeps a tab that has something in it', async () => {
    const { tabId, bridge } = await openReadyChat();
    bridge.event({ kind: 'user', text: 'hello' });
    resumeWorktree(tabId, row('fix-login', { session: ROW_SESSION }));
    await settled();
    expect(tabIds()).toHaveLength(2);
    expect(tabIds()[0]).toBe(tabId);
  });

  it('keeps a tab whose first message has yet to reach Claude, message and all', async () => {
    const message = { id: 'q1', text: 'fix the login', images: [], state: 'waiting' as const };
    const { tabId } = await openReadyChat();
    patchChat(tabId, { waiting: [message] });
    resumeWorktree(tabId, row('fix-login', { session: ROW_SESSION }));
    openWorktreeChat(tabId, row('fix-login'));
    terminal().activateTab(1, tabId);
    showWorktreeList(1, ROOT);
    await settled();
    expect(tabIds()).toHaveLength(4);
    expect(tabIds()[0]).toBe(tabId);
    expect(chat(tabId)?.waiting).toEqual([message]);
  });

  it('goes to the tab that already holds the session', async () => {
    const { tabId } = await openReadyChat();
    const holder = openChatTab({ resume: ROW_SESSION });
    terminal().activateTab(1, tabId);
    resumeWorktree(tabId, row('fix-login', { session: ROW_SESSION }));
    expect(terminal().active[1]).toBe(holder);
    expect(tabIds()).toHaveLength(2);
  });

  it('starts a new conversation from its past where the person chose that', async () => {
    const { tabId } = await openReadyChat();
    openChatTab({ resume: ROW_SESSION });
    terminal().activateTab(1, tabId);
    resumeWorktree(tabId, row('fix-login', { session: ROW_SESSION }), { fork: true });
    const opened = terminal().active[1] ?? '';
    expect(terminal().tabs[opened]).toMatchObject({ resume: ROW_SESSION, fork: true, cwd: ROOT });
  });

  it('starts one the person took over saying so', async () => {
    const { tabId } = await openReadyChat();
    resumeWorktree(tabId, row('fix-login', { session: ROW_SESSION }), { takesOver: true });
    const opened = terminal().active[1] ?? '';
    expect(terminal().tabs[opened]).toMatchObject({ resume: ROW_SESSION, takesOver: true });
  });

  it('does nothing without a session, or with something that is not a session id', async () => {
    const { tabId } = await openReadyChat();
    resumeWorktree(tabId, row('fix-login'));
    resumeWorktree(tabId, row('fix-login', { session: '--dangerously-skip-permissions' }));
    expect(tabIds()).toEqual([tabId]);
  });

  it('starts a new conversation in a worktree that is there, by its name', async () => {
    const { tabId } = await openReadyChat();
    setDraftText(tabId, 'half a thought');
    openWorktreeChat(tabId, row('fix-login'));
    expect(tabIds()).toHaveLength(2);
    expect(terminal().tabs[tabIds()[1] ?? '']).toMatchObject({
      kind: 'claude',
      cwd: ROOT,
      chat: true,
      worktree: { name: 'fix-login', base: 'fresh', setsBase: false, isExisting: true },
    });
  });

  it('never starts one by a name that could not be a worktree’s', async () => {
    const { tabId } = await openReadyChat();
    for (const name of ['', 'feature/login', '--resume', 'a b', 'x.lock']) {
      openWorktreeChat(tabId, row(name));
    }
    expect(tabIds()).toEqual([tabId]);
  });
});

describe('removing a worktree from the list', () => {
  it('asks the bridge without waiting for a `claude`, and reads the list again', async () => {
    const { tabId, bridge } = await openReadyChat({}, [row('fix-login')]);
    const removal = removeWorktree(tabId, row('fix-login'), false);
    expect(worktrees(tabId).removing).toEqual([worktreePath('fix-login')]);
    const command = await bridge.answer('worktree_remove', {
      type: 'worktree_removed',
      ok: true,
      reason: '',
      isBranchDeleted: true,
    });
    expect(command).toMatchObject({ path: worktreePath('fix-login'), force: false, wait: false });
    await expect(removal).resolves.toEqual({ ok: true, reason: '', isBranchDeleted: true });
    expect(worktrees(tabId).removing).toEqual([]);
    expect(bridge.waiting('list_worktrees')).toMatchObject([{ detail: true }]);
    await bridge.answer('list_worktrees', { ...LIST, worktrees: [] });
    expect(worktrees(tabId).rows).toEqual([]);
  });

  it('passes on why the bridge refused, with `force` when the person confirmed', async () => {
    const { tabId, bridge } = await openReadyChat();
    const removal = removeWorktree(tabId, row('fix-login'), true);
    const command = await bridge.answer('worktree_remove', {
      type: 'worktree_removed',
      ok: false,
      reason: 'locked',
      isBranchDeleted: false,
    });
    expect(command.force).toBe(true);
    await expect(removal).resolves.toEqual({ ok: false, reason: 'locked', isBranchDeleted: false });
  });

  it('counts a bridge that could not run it, or said nothing for 90 s, as failed', async () => {
    const { tabId, bridge } = await openReadyChat();
    const refused = removeWorktree(tabId, row('fix-login'), false);
    await bridge.answer('worktree_remove', { type: 'worktree_failed' });
    await expect(refused).resolves.toEqual({ ok: false, reason: 'failed', isBranchDeleted: false });
    await bridge.answer('list_worktrees', { ...LIST, worktrees: [] });
    vi.useFakeTimers();
    const silent = removeWorktree(tabId, row('fix-login'), false);
    await vi.advanceTimersByTimeAsync(89_000);
    expect(worktrees(tabId).removing).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1000);
    await expect(silent).resolves.toMatchObject({ ok: false, reason: 'failed' });
  });

  it('never asks to remove a worktree a tab’s session is in', async () => {
    const { tabId, bridge } = await openReadyChat();
    const user = openChatTab();
    showChat(user, { worktree: sessionWorktree('fix-login') });
    await expect(removeWorktree(tabId, row('fix-login'), true)).resolves.toEqual({
      ok: false,
      reason: 'busy',
      isBranchDeleted: false,
    });
    expect(bridge.sent('worktree_remove')).toEqual([]);
  });
});

describe('reading the session’s worktree again', () => {
  it('replaces what the chip shows with what the bridge found', async () => {
    const { tabId, bridge } = await openReadyChat();
    useChatStore.getState().setWorktree(tabId, sessionWorktree('fix-login'));
    const read = refreshSessionWorktree(tabId);
    const command = await bridge.answer('worktree_status', {
      type: 'worktree_status',
      path: worktreePath('fix-login'),
      worktree: sessionWorktree('fix-login', {
        changes: 3,
        insertions: 42,
        deletions: 7,
        ahead: 2,
      }),
    });
    await read;
    expect(command.path).toBe(worktreePath('fix-login'));
    expect(chat(tabId)?.worktree).toMatchObject({
      changes: 3,
      insertions: 42,
      deletions: 7,
      ahead: 2,
    });
  });

  it('shows the counts as unknown when the bridge could not say', async () => {
    const { tabId, bridge } = await openReadyChat();
    useChatStore.getState().setWorktree(tabId, sessionWorktree('fix-login', { changes: 3 }));
    const read = refreshSessionWorktree(tabId);
    await bridge.answer('worktree_status', { type: 'worktree_failed' });
    await read;
    expect(chat(tabId)?.worktree).toMatchObject({
      name: 'fix-login',
      changes: null,
      insertions: null,
      deletions: null,
      ahead: null,
    });
  });

  it('leaves alone a session that moved on meanwhile, and asks nothing outside a worktree', async () => {
    const { tabId, bridge } = await openReadyChat();
    await refreshSessionWorktree(tabId);
    expect(bridge.sent('worktree_status')).toEqual([]);
    useChatStore.getState().setWorktree(tabId, sessionWorktree('fix-login'));
    const read = refreshSessionWorktree(tabId);
    const moved = sessionWorktree('other');
    useChatStore.getState().setWorktree(tabId, moved);
    await bridge.answer('worktree_status', {
      type: 'worktree_status',
      path: worktreePath('fix-login'),
      worktree: sessionWorktree('fix-login', { changes: 9 }),
    });
    await read;
    expect(chat(tabId)?.worktree).toBe(moved);
  });
});

describe('opening tabs from the "+" menu', () => {
  it('opens a Claude tab with the switch on, for that tab only', () => {
    const id = openWorktreeTab(1, ROOT);
    expect(terminal().tabs[id]).toMatchObject({ kind: 'claude', cwd: ROOT, chat: true });
    expect(terminal().tabs[id]).not.toHaveProperty('worktree');
    expect(worktrees(id).isOn).toBe(true);
    expect(isSwitchRemembered(ROOT)).toBe(false);
    // The switch stays on when the tab's session starts.
    playBridge(id).hello();
    expect(worktrees(id).isOn).toBe(true);
  });

  it('shows the list in the active tab when that is an unused chat of the folder', async () => {
    const { tabId } = await openReadyChat();
    showWorktreeList(1, ROOT);
    expect(tabIds()).toEqual([tabId]);
    expect(worktrees(tabId).segment).toBe('worktrees');
  });

  it('shows it in an unused chat with Codex too', async () => {
    const { tabId } = await openReadyChat({ provider: 'codex' });
    showWorktreeList(1, ROOT);
    expect(tabIds()).toEqual([tabId]);
    expect(worktrees(tabId).segment).toBe('worktrees');
  });

  it('opens either with the agent it is told', () => {
    const started = openWorktreeTab(1, ROOT, 'codex');
    expect(terminal().tabs[started]).toMatchObject({ provider: 'codex', cwd: ROOT, chat: true });
    expect(worktrees(started).isOn).toBe(true);
    showWorktreeList(1, '/work/other', 'codex');
    const [, listed = ''] = tabIds();
    expect(terminal().tabs[listed]).toMatchObject({ provider: 'codex', cwd: '/work/other' });
    expect(worktrees(listed).segment).toBe('worktrees');
  });

  it('opens a new tab for the list otherwise', async () => {
    const { tabId, bridge } = await openReadyChat();
    bridge.event({ kind: 'user', text: 'hello' });
    showWorktreeList(1, ROOT);
    showWorktreeList(1, '/work/other');
    const [, sameFolder, otherFolder] = tabIds();
    expect(tabIds()).toHaveLength(3);
    expect(worktrees(tabId).segment).toBe('recent');
    expect(terminal().tabs[sameFolder ?? '']).toMatchObject({ cwd: ROOT, chat: true });
    expect(worktrees(sameFolder ?? '').segment).toBe('worktrees');
    expect(terminal().tabs[otherFolder ?? '']).toMatchObject({ cwd: '/work/other', chat: true });
  });
});
