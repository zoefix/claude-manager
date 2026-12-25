// Plays sub-sessions on a stand-in for the daemon through the app's own flows: Claude asks for one
// and the daemon puts its card in the conversation; the card is answered here, or the daemon
// decides it; a sub-session that started runs in a host of the daemon's own, and its tab opens
// under its parent on that host, once.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { escapeChat } from '../chatActions';
import { forgetChat } from '../chatTabs';
import { tabActivityOf } from '../tabActivity';
import { tabProvider } from '../tabProvider';
import { skipAsked, startAsked } from './subSessionActions';
import { forgetStarts } from './subSessionAdopt';
import { sessionTabOf } from './subSessionIds';
import { REPORT_HEAD, startAskOf } from './subSessionModel';
import { useSubSessionStore } from './subSessionStore';
import {
  chat,
  childOf,
  childrenOf,
  pass,
  startCard,
  terminal,
  userTexts,
} from './subSessionTestParts';
import { CWD, playSubSessions, SLOT } from './subSessionTestPlay';
import { parseTaskBrief } from './taskBrief';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (tabId: string) => forgetChat(tabId),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  terminalSizeOf: () => null,
}));

const play = playSubSessions();
const { connect, openParent, say, askStart } = play;

const PARENT_WORDS = 'Split the login fix off into a sub-session.';
const TASK = {
  title: 'Fix login',
  prompt: 'Fix the token refresh in src/auth.rs, then run the tests.',
  context: 'Tokens expire after an hour and the refresh never runs.',
};
const ANSWER = (card: string, isStarted: boolean) => ({
  kind: 'answer',
  card,
  answer: { kind: 'subSession', isStarted },
});

beforeEach(() => play.setUp());
afterEach(() => play.tearDown());

const sessionOf = (parent: string) => startAskOf(startCard(parent)?.input)?.session ?? null;

describe('a sub-session Claude asks for', () => {
  it('waits on a card, and on Start opens under its parent on the host the daemon runs it in', async () => {
    const parent = await openParent();
    await say(parent, PARENT_WORDS);
    const card = await askStart(parent, TASK);

    // The parent's turn waits on the card: amber in the list, and nothing opened yet.
    expect(startCard(parent)).toMatchObject({ id: card, state: 'pending' });
    expect(tabActivityOf(chat(parent))).toBe('waiting');
    expect(childOf(parent)).toBeUndefined();

    play.holdStarts();
    startAsked(parent, card);
    await pass(100);
    // It waits on the card, starting, until the daemon's word comes; nothing is asked meanwhile.
    expect(startCard(parent)).toMatchObject({ state: 'pending', isAnswering: true });
    expect(tabActivityOf(chat(parent))).not.toBe('waiting');
    await play.decideStart(card);
    expect(startCard(parent)?.state).toBe('allowed');
    expect(play.answers(parent)).toEqual([ANSWER(card, true)]);
    const session = sessionOf(parent);
    const child = childOf(parent);
    if (!session || !child) throw new Error('no sub-session opened');
    expect(child).toMatchObject({ parent, isBackground: true, cwd: CWD, chat: true });
    expect(child.resume).toBe(session);
    expect(terminal().active[SLOT]).toBe(parent);
    expect(useSubSessionStore.getState().titles[child.id]).toBe(TASK.title);

    // It takes up the host the daemon started it in: no second `claude`, and its brief is there.
    const started = play.starts.length;
    await connect(child.id);
    expect(play.starts).toHaveLength(started);
    expect(chat(child.id).sessionId).toBe(session);
    expect(parseTaskBrief(userTexts(child.id)[0] ?? '')).toMatchObject({
      title: TASK.title,
      task: TASK.prompt,
      context: TASK.context,
    });
    expect(sessionTabOf(SLOT, session)).toBe(child.id);

    // Seen again, as after a reconnect, it opens nothing more.
    await play.reopen(parent);
    await pass(3000);
    expect(childrenOf(parent)).toHaveLength(1);
  });

  it('opens at once, with no card waiting, when the daemon starts it for the person', async () => {
    const parent = await openParent();
    await say(parent, PARENT_WORDS);
    await askStart(parent, { ...TASK, isAsked: true });
    expect(startCard(parent)?.state).toBe('allowed');
    expect(tabActivityOf(chat(parent))).not.toBe('waiting');
    expect(childOf(parent)).toMatchObject({ parent, resume: sessionOf(parent) });
    expect(play.answers(parent)).toEqual([]);
  });

  it.each([
    ['claude', 'codex'],
    ['codex', 'claude'],
  ] as const)('opens with its own agent under its parent’s: %s to %s', async (own, other) => {
    const parent = await openParent(undefined, own);
    await askStart(parent, { ...TASK, provider: other, isAsked: true });
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    expect(child).toMatchObject({ parent, cwd: CWD, resume: sessionOf(parent) });
    expect([tabProvider(parent), tabProvider(child.id)]).toEqual([own, other]);
    // On the host it runs in, it is still the same.
    await connect(child.id);
    expect([tabProvider(parent), tabProvider(child.id)]).toEqual([own, other]);
    expect(terminal().tabs[child.id]?.parent).toBe(parent);
  });

  it('opens nothing when the person skips it, by Skip or Esc', async () => {
    const parent = await openParent();
    await say(parent, PARENT_WORDS);
    const first = await askStart(parent, TASK);
    skipAsked(parent, first);
    expect(startCard(parent)?.state).toBe('denied');
    await pass(100);
    const second = await askStart(parent, TASK);
    expect(escapeChat(parent)).toBe(true);
    await pass(3000);
    expect(childOf(parent)).toBeUndefined();
    expect(play.answers(parent)).toEqual([ANSWER(first, false), ANSWER(second, false)]);
    expect(startCard(parent)).toMatchObject({ id: second, state: 'denied' });
  });

  it('opens nothing when the daemon refuses it, and says why on the card', async () => {
    const parent = await openParent();
    await askStart(parent, { ...TASK, isAsked: true }, 'limit');
    expect(startCard(parent)?.state).toBe('denied');
    expect(startAskOf(startCard(parent)?.input)?.refusal).toBe('limit');
    await pass(3000);
    expect(childOf(parent)).toBeUndefined();
  });

  it('stays closed once the person closed its tab, the app started again or not', async () => {
    const parent = await openParent();
    await askStart(parent, { ...TASK, isAsked: true });
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    play.close(child.id);
    await play.reopen(parent);
    await pass(3000);
    expect(childOf(parent)).toBeUndefined();
    // A new launch looks at the card again: the host went with the tab.
    forgetStarts();
    await play.reopen(parent);
    await pass(3000);
    expect(childOf(parent)).toBeUndefined();
    expect(sessionTabOf(SLOT, sessionOf(parent) ?? '')).toBeNull();
  });

  it('opens when the app starts after a phone pressed Start, the daemon still running it', async () => {
    const parent = await openParent();
    await askStart(parent, { ...TASK, isAsked: true });
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    // Its tab is gone as the app quit, but not its host: the app never closed it.
    forgetChat(child.id);
    terminal().closeTab(child.id);
    forgetStarts();
    await play.reopen(parent);
    expect(childOf(parent)).toMatchObject({
      parent,
      isBackground: true,
      resume: sessionOf(parent),
    });
  });

  it('leaves alone a host another window’s tab took up', async () => {
    const parent = await openParent();
    await askStart(parent, { ...TASK, isAsked: true });
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await connect(child.id);
    await pass(100);
    // The tab is another window's now: this one has none, and the host holds that tab's record.
    forgetChat(child.id);
    releaseChatHost(child.id);
    terminal().closeTab(child.id);
    forgetStarts();
    await play.reopen(parent);
    await pass(3000);
    expect(childOf(parent)).toBeUndefined();
  });

  it('stays open, a level up, when its parent closes', async () => {
    const parent = await openParent();
    await askStart(parent, { ...TASK, isAsked: true });
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    terminal().closeTab(parent);
    expect(terminal().tabs[child.id]).toBeDefined();
    expect(terminal().tabs[child.id]?.parent).toBeUndefined();
  });
});

describe('what a sub-session reports back', () => {
  it('reads as a report in its parent, not as the person’s words', async () => {
    const parent = await openParent();
    const text = `${REPORT_HEAD}\n\n"Fix login" (id x) finished a turn. Its last reply:\n> Done.`;
    await play.report(parent, text);
    expect(chat(parent).items.at(-1)).toMatchObject({ kind: 'user', text, isReport: true });
  });
});
