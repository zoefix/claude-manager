import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { followSubSessions } from './subSessionLinks';
import { keepLink, nameSubSession, useSubSessionStore } from './subSessionStore';

const PARENT = '11111111-1111-4111-8111-111111111111';
const CHILD = '22222222-2222-4222-8222-222222222222';

const terminal = () => useTerminalStore.getState();
const chats = () => useChatStore.getState();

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
  function putBack(): { parent: string; child: string } {
    followSubSessions();
    keepLink(CHILD, { parent: PARENT, title: 'Fix login', at: 1 });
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
