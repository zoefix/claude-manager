import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { carrySubSession, sessionTabOf, subSessionIdOf } from './subSessionIds';
import { followSubSessions } from './subSessionLinks';
import { keepLink, nameSubSession, useSubSessionStore } from './subSessionStore';

const PARENT = '11111111-1111-4111-8111-111111111111';
const CHILD = '22222222-2222-4222-8222-222222222222';
const STAND_IN = '33333333-3333-4333-8333-333333333333';
const REWOUND = '44444444-4444-4444-8444-444444444444';

const terminal = () => useTerminalStore.getState();
const chats = () => useChatStore.getState();
const links = () => useSubSessionStore.getState().links;

/** A chat tab whose session says hello with `session`. */
function sessionIn(tabId: string, session: string): void {
  showChat(tabId, { sessionId: session });
}

afterEach(() => {
  for (const tabId of Object.keys(terminal().tabs)) chats().remove(tabId);
  terminal().closeAll();
  useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
});

describe('the link to the parent across launches', () => {
  it('is kept by session id once both sessions are known, and nests them again later', () => {
    followSubSessions();
    const parent = terminal().openTab(1, 'claude', '/work/app', { chat: true });
    const child = terminal().openTab(1, 'claude', '/work/app', { chat: true, parent });
    nameSubSession(child, 'Fix login');
    sessionIn(child, CHILD);
    sessionIn(parent, PARENT);
    expect(useSubSessionStore.getState().links[CHILD]).toMatchObject({
      parent: PARENT,
      title: 'Fix login',
    });

    // The window closed: the tabs are gone, the link is not. Both are taken up again.
    for (const tabId of [parent, child]) chats().remove(tabId);
    terminal().closeAll();
    useSubSessionStore.setState({ titles: {} });
    const again = terminal().openTab(1, 'claude', '/work/app', { chat: true, resume: CHILD });
    const parentAgain = terminal().openTab(1, 'claude', '/work/app', {
      chat: true,
      resume: PARENT,
    });
    sessionIn(again, CHILD);
    expect(terminal().tabs[again]?.parent).toBeUndefined();
    sessionIn(parentAgain, PARENT);
    expect(terminal().tabs[again]?.parent).toBe(parentAgain);
    expect(terminal().order[1]).toEqual([parentAgain, again]);
    expect(useSubSessionStore.getState().titles[again]).toBe('Fix login');
  });

  it('nests nothing across accounts', () => {
    followSubSessions();
    keepLink(CHILD, { parent: PARENT, title: 'Fix login', at: 1 });
    const parent = terminal().openTab(1, 'claude', '/work/app', { chat: true });
    const child = terminal().openTab(2, 'claude', '/work/app', { chat: true });
    sessionIn(parent, PARENT);
    sessionIn(child, CHILD);
    expect(terminal().tabs[child]?.parent).toBeUndefined();
  });

  it('keeps only well-formed links, the newest first', () => {
    keepLink('bad id!', { parent: PARENT, title: 'x', at: 1 });
    keepLink(CHILD, { parent: CHILD, title: 'self', at: 1 });
    expect(useSubSessionStore.getState().links).toEqual({});
    for (let index = 0; index < 305; index += 1) {
      keepLink(`child-${index}`, { parent: PARENT, title: String(index), at: index });
    }
    const links = Object.keys(useSubSessionStore.getState().links);
    expect(links).toHaveLength(300);
    expect(links[0]).toBe('child-304');
    expect(links).not.toContain('child-0');
  });
});

describe('a sub-session put back nested after its page loaded again', () => {
  /** The window's tabs as the background service gave them back: nested, without titles. */
  function putBack(title = 'Fix login'): { parent: string; child: string } {
    followSubSessions();
    keepLink(CHILD, { parent: PARENT, title, at: 1 });
    const parent = terminal().openTab(1, 'claude', '/work/app', { chat: true });
    const child = terminal().openTab(1, 'claude', '/work/app', { chat: true, parent });
    return { parent, child };
  }

  it('gets its title back from its link, which keeps it', () => {
    const { parent, child } = putBack();
    sessionIn(child, CHILD);
    expect(useSubSessionStore.getState().titles[child]).toBe('Fix login');
    sessionIn(parent, PARENT);
    expect(useSubSessionStore.getState().titles[child]).toBe('Fix login');
    expect(useSubSessionStore.getState().links[CHILD]?.title).toBe('Fix login');
  });

  it('gets none from a link that only holds its folder’s name', () => {
    const { parent, child } = putBack('app');
    sessionIn(child, CHILD);
    sessionIn(parent, PARENT);
    expect(useSubSessionStore.getState().titles[child]).toBeUndefined();
  });

  it('keeps its title when both sessions are heard at once, the parent first', () => {
    const { parent, child } = putBack();
    showChat(parent, { sessionId: null });
    showChat(child, { sessionId: null });
    useChatStore.setState((state) => {
      const next = { ...state.chats };
      for (const [tabId, sessionId] of [
        [parent, PARENT],
        [child, CHILD],
      ] as const) {
        const chat = next[tabId];
        if (chat) next[tabId] = { ...chat, sessionId };
      }
      return { chats: next };
    });
    expect(useSubSessionStore.getState().titles[child]).toBe('Fix login');
    expect(useSubSessionStore.getState().links[CHILD]?.title).toBe('Fix login');
  });
});

describe('a sub-session whose agent names its conversation itself', () => {
  /** Opens a tab under `parent`, if any, whose conversation has no name of its own yet. */
  function openUnder(parent: string | undefined): string {
    const child = terminal().openTab(1, 'claude', '/work/app', {
      chat: true,
      provider: 'codex',
      ...(parent ? { parent } : {}),
    });
    terminal().updateTab(child, { standIn: STAND_IN });
    return child;
  }

  function nested(): { parent: string; child: string } {
    followSubSessions();
    const parent = terminal().openTab(1, 'claude', '/work/app', { chat: true });
    sessionIn(parent, PARENT);
    const child = openUnder(parent);
    nameSubSession(child, 'Fix login');
    sessionIn(child, STAND_IN);
    return { parent, child };
  }

  it('is linked by its name once it has one, and by nothing it went by until then', () => {
    const { child } = nested();
    expect(Object.keys(links())).toEqual([STAND_IN]);
    sessionIn(child, CHILD);
    expect(links()).toEqual({
      [CHILD]: { parent: PARENT, title: 'Fix login', at: expect.any(Number) },
    });
    expect(subSessionIdOf(child)).toBe(CHILD);
  });

  it('is what another agent’s stays linked to, once it is the parent and gets its name', () => {
    followSubSessions();
    const parent = openUnder(undefined);
    sessionIn(parent, STAND_IN);
    const child = terminal().openTab(1, 'claude', '/work/app', {
      chat: true,
      parent,
      resume: CHILD,
    });
    nameSubSession(child, 'Fix login');
    sessionIn(child, CHILD);
    expect(links()[CHILD]).toMatchObject({ parent: STAND_IN, title: 'Fix login' });
    sessionIn(parent, PARENT);
    expect(links()).toEqual({
      [CHILD]: { parent: PARENT, title: 'Fix login', at: expect.any(Number) },
    });
  });

  it('is linked by its name when it got that while the app was away', () => {
    followSubSessions();
    keepLink(STAND_IN, { parent: PARENT, title: 'Fix login', at: 1 });
    const parent = terminal().openTab(1, 'claude', '/work/app', { chat: true });
    const child = openUnder(parent);
    sessionIn(child, CHILD);
    expect(links()).toEqual({ [CHILD]: { parent: PARENT, title: 'Fix login', at: 1 } });
  });

  it('keeps its title and the id its parent was given when it starts over in another tab', () => {
    const { parent, child } = nested();
    sessionIn(child, CHILD);
    const next = openUnder(parent);
    carrySubSession(child, next, undefined);
    chats().remove(child);
    terminal().closeTab(child);
    useSubSessionStore.setState({ titles: {} });
    for (const session of [STAND_IN, REWOUND]) {
      sessionIn(next, session);
      expect(useSubSessionStore.getState().titles[next]).toBe('Fix login');
      expect(sessionTabOf(1, CHILD)).toBe(next);
    }
    expect(Object.keys(links()).sort()).toEqual([CHILD, REWOUND]);
    expect(links()[REWOUND]).toMatchObject({ parent: PARENT, title: 'Fix login', id: CHILD });
  });
});
