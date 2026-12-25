import { afterEach, describe, expect, it } from 'vitest';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import { defaultFolderFor, useTerminalStore } from './terminalStore';

const store = () => useTerminalStore.getState();
const UNNAMED: WorktreeLaunch = { name: null, base: 'head', setsBase: true, isExisting: false };

afterEach(() => {
  store().closeAll();
  useTerminalStore.setState({ recentFolders: [] });
});

describe('a tab’s worktree launch', () => {
  it('is kept with the tab, and absent from a tab that starts in its folder', () => {
    const launched = store().openTab(1, 'claude', '/work/app', { chat: true, worktree: UNNAMED });
    const plain = store().openTab(1, 'claude', '/work/app', { chat: true });
    expect(store().tabs[launched]?.worktree).toEqual(UNNAMED);
    expect(store().tabs[plain]).not.toHaveProperty('worktree');
  });

  it('takes the name the CLI picked, so the tab opens the same worktree again', () => {
    const id = store().openTab(1, 'claude', '/work/app', { chat: true, worktree: UNNAMED });
    store().nameWorktree(id, 'bright-running-fox');
    expect(store().tabs[id]?.worktree).toEqual({ ...UNNAMED, name: 'bright-running-fox' });
    // The first name stands: a session that later moves elsewhere does not rename the launch.
    store().nameWorktree(id, 'another');
    expect(store().tabs[id]?.worktree?.name).toBe('bright-running-fox');
  });

  it('keeps a name the person typed', () => {
    const worktree = { ...UNNAMED, name: 'typed' };
    const id = store().openTab(1, 'claude', '/work/app', { chat: true, worktree });
    store().nameWorktree(id, 'reported');
    expect(store().tabs[id]?.worktree?.name).toBe('typed');
  });

  it('takes no name that could not be given on a command line', () => {
    const id = store().openTab(1, 'claude', '/work/app', { chat: true, worktree: UNNAMED });
    for (const name of ['', 'feature/login', '--resume', 'a b', 'x.lock', 'a..b']) {
      store().nameWorktree(id, name);
    }
    expect(store().tabs[id]?.worktree).toEqual(UNNAMED);
  });

  it('leaves a tab without a launch, and one that is gone, alone', () => {
    const plain = store().openTab(1, 'claude', '/work/app', { chat: true });
    const before = store().tabs;
    store().nameWorktree(plain, 'fix-login');
    store().nameWorktree('tab-nowhere', 'fix-login');
    expect(store().tabs).toBe(before);
  });
});

describe('the session a tab holds', () => {
  it('becomes the one its conversation is saved in, so the tab starts again in it', () => {
    const id = store().openTab(1, 'claude', '/work/app', { chat: true, parent: 'tab-parent' });
    expect(store().tabs[id]?.resume).toBeUndefined();
    store().holdSession(id, 'child-session');
    expect(store().tabs[id]?.resume).toBe('child-session');
    // After `/clear` it is the new one.
    store().holdSession(id, 'after-clear');
    expect(store().tabs[id]?.resume).toBe('after-clear');
  });

  it('is no longer a fork once the fork has a file of its own', () => {
    const id = store().openTab(1, 'claude', '/work/app', { chat: true, resume: 'a', fork: true });
    store().holdSession(id, 'forked');
    expect(store().tabs[id]).toMatchObject({ resume: 'forked' });
    expect(store().tabs[id]).not.toHaveProperty('fork');
  });

  it('never makes a fork hold the session it was made from', () => {
    const id = store().openTab(1, 'claude', '/work/app', { chat: true, resume: 'a', fork: true });
    const before = store().tabs;
    // The fork's hello may still name the original before its own id is known.
    store().holdSession(id, 'a');
    expect(store().tabs).toBe(before);
    expect(store().tabs[id]).toMatchObject({ resume: 'a', fork: true });
  });

  it('changes nothing when it is the same, or the tab is gone', () => {
    const id = store().openTab(1, 'claude', '/work/app', { chat: true, resume: 'same' });
    const before = store().tabs;
    store().holdSession(id, 'same');
    store().holdSession(id, '');
    store().holdSession('tab-nowhere', 'other');
    expect(store().tabs).toBe(before);
  });
});

describe('a tab opened to read a conversation', () => {
  const options = { chat: true, provider: 'codex', resume: 'past-session' } as const;

  it('is over from the start: nothing connects in it', () => {
    const id = store().openTab(1, 'claude', '/work/app', { ...options, isPast: true });
    expect(store().tabs[id]).toMatchObject({
      phase: 'exited',
      isPast: true,
      resume: 'past-session',
      exitCode: null,
      endedByStop: false,
    });
    expect(store().active[1]).toBe(id);
  });

  it('starts as any other where there is no conversation to read, or it is to go on', () => {
    const { resume: _none, ...unnamed } = options;
    for (const more of [{ ...unnamed, isPast: true }, options]) {
      const id = store().openTab(1, 'claude', '/work/app', more);
      expect(store().tabs[id]?.phase).toBe('connecting');
      expect(store().tabs[id]).not.toHaveProperty('isPast');
    }
  });
});

describe('the folder a new tab opens in', () => {
  it('is a recent folder inside a shared one, however Windows spells either', () => {
    const shared = [String.raw`\\?\C:\Users\user1\work`];
    expect(
      defaultFolderFor(shared, [String.raw`D:\other`, String.raw`c:\users\user1\work\app`]),
    ).toBe(String.raw`c:\users\user1\work\app`);
    expect(defaultFolderFor(shared, [String.raw`C:\Users\user1\workshop`])).toBe(shared[0]);
    expect(defaultFolderFor([], [String.raw`C:\Users\user1\work`])).toBeNull();
  });
});

describe('sub-sessions in the list', () => {
  const order = () => store().order[1];

  it('go after the sub-sessions their parent already has, and stay out of sight if asked', () => {
    const parent = store().openTab(1, 'claude', '/work/app', { chat: true });
    const first = store().openTab(1, 'claude', '/work/app', { chat: true, parent });
    const nested = store().openTab(1, 'claude', '/work/app', { chat: true, parent: first });
    const other = store().openTab(1, 'claude', '/work/app', { chat: true });
    store().activateTab(1, parent);
    const second = store().openTab(1, 'claude', '/work/app', {
      chat: true,
      parent,
      isBackground: true,
    });
    expect(order()).toEqual([parent, first, nested, second, other]);
    expect(store().tabs[second]).toMatchObject({ parent, isBackground: true });
    expect(store().active[1]).toBe(parent);
    store().activateTab(1, second);
    expect(store().tabs[second]).not.toHaveProperty('isBackground');
  });

  it('show at once when nothing else is on screen', () => {
    const id = store().openTab(1, 'claude', '/work/app', { chat: true, isBackground: true });
    expect(store().active[1]).toBe(id);
    expect(store().tabs[id]).not.toHaveProperty('isBackground');
  });

  it('move up a level when their parent closes, never closing with it', () => {
    const root = store().openTab(1, 'claude', '/work/app', { chat: true });
    const middle = store().openTab(1, 'claude', '/work/app', { chat: true, parent: root });
    const leaf = store().openTab(1, 'claude', '/work/app', { chat: true, parent: middle });
    store().closeTab(middle);
    expect(order()).toEqual([root, leaf]);
    expect(store().tabs[leaf]?.parent).toBe(root);
    store().closeTab(root);
    expect(store().tabs[leaf]).not.toHaveProperty('parent');
  });

  it('can be linked again later, moving with what is under them, but never into a loop', () => {
    const a = store().openTab(1, 'claude', '/work/app', { chat: true });
    const b = store().openTab(1, 'claude', '/work/app', { chat: true });
    const c = store().openTab(1, 'claude', '/work/app', { chat: true, parent: b });
    const d = store().openTab(1, 'claude', '/work/app', { chat: true });
    store().setParent(b, d);
    expect(order()).toEqual([a, d, b, c]);
    store().setParent(d, c);
    expect(store().tabs[d]).not.toHaveProperty('parent');
    const elsewhere = store().openTab(2, 'claude', '/work/app', { chat: true });
    store().setParent(a, elsewhere);
    expect(store().tabs[a]).not.toHaveProperty('parent');
    store().setParent(b, null);
    expect(store().tabs[b]).not.toHaveProperty('parent');
  });
});
