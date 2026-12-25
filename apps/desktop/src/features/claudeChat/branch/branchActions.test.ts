import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type HostClient, holdChatHost, releaseChatHost } from '@/features/terminal/chatHosts';
import { withLabel } from '@/features/terminal/conversationLabels';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ConversationLabel, ConversationLabels, IndexedConversation } from '@/ipc/types';
import { toastQueue } from '@/ui/Toast';
import type { ChatItem } from '../chatModel';
import { send } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { patchChat, setRunning, showChat } from '../chatTestKit';
import { forgetHistory, receiveHistory } from '../history/historyStore';
import { chatHostOf } from '../hosting/hostTestKit';
import { saidProvider } from '../provider';
import { logChatTab } from '../sessionLog';
import { sessionTabOf } from '../subSession/subSessionIds';
import { followSubSessions } from '../subSession/subSessionLinks';
import { keepLink, useSubSessionStore } from '../subSession/subSessionStore';
import { branch, pointAfter } from './branchActions';
import { joinDraft, takeHandover } from './handover';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));
vi.mock('@/features/terminal/tabActions', () => ({
  closeTab: (id: string) => useTerminalStore.getState().closeTab(id),
}));
vi.mock('../sessionLog', () => ({ logChatTab: vi.fn() }));

const SESSION = '11111111-2222-4333-8444-555555555555';
const COPY = '22222222-2222-4333-8444-555555555555';
const PROMPT = '33333333-2222-4333-8444-555555555555';
const OTHER = '44444444-2222-4333-8444-555555555555';
const STAND_IN = '55555555-2222-4333-8444-555555555555';
const NAMED = '66666666-2222-4333-8444-555555555555';
const ACCOUNT = 'account';

const terminal = () => useTerminalStore.getState();
const lastCommand = () => vi.mocked(send).mock.calls.at(-1)?.[1] as { requestId: string };

function openChat(): string {
  const before = terminal().openTab(1, 'claude', '/work', { chat: true });
  const id = terminal().openTab(1, 'claude', '/work', { chat: true });
  const after = terminal().openTab(1, 'claude', '/work', { chat: true });
  terminal().activateTab(1, id);
  showChat(id, { cli: '2.1.325', model: null, effort: null, sessionId: SESSION });
  return [before, id, after][1] as string;
}

/** With an agent that copies its conversations, and names them, itself. */
function openCodex(): string {
  const id = terminal().openTab(1, 'claude', '/work', { chat: true, provider: 'codex' });
  showChat(id, { cli: null, model: null, effort: null, sessionId: SESSION });
  return id;
}

/** The tab's new conversation runs: it goes by a stand-in until its agent names it. */
function goesBy(tabId: string, session: string): void {
  if (session === STAND_IN) terminal().updateTab(tabId, { standIn: session });
  showChat(tabId, { cli: null, model: null, effort: null, sessionId: session });
}

function answer(tabId: string, id: string | null, images = 0, prompt = 'fix the login') {
  receiveHistory(tabId, {
    type: 'session_copied',
    requestId: lastCommand().requestId,
    id,
    prompt,
    images,
  });
}

/**
 * The account's titles and pins, kept as the background service keeps them for the tab's host.
 * `indexed` is what its list knows of the conversations; `refused` holds what it turns down: a
 * method, or a method and the session it is for.
 */
function keepLabels(tabId: string, ...labels: ConversationLabel[]) {
  let kept: ConversationLabels = { instance: ACCOUNT, labels };
  const refused = new Set<string>();
  const indexed: Partial<IndexedConversation>[] = [];
  const call = async (method: string, params: Partial<ConversationLabel>) => {
    const { session = '', title, pinned } = params;
    if (refused.has(method) || refused.has(`${method} ${session}`)) throw new Error('refused');
    if (method === 'conversations.index') return { conversations: indexed };
    if (method === 'conversations.rename') {
      kept = withLabel(kept, session, (label) => ({ ...label, ...(title ? { title } : {}) }));
    } else if (method === 'conversations.pin') {
      kept = withLabel(kept, session, (label) => ({ ...label, pinned: pinned === true }));
    }
    return kept;
  };
  const client = { call } as unknown as HostClient;
  // Whom the host says it is with stands above the tab's own word.
  const said = saidProvider(terminal().tabs[tabId]?.provider);
  holdChatHost(tabId, chatHostOf('host', { instance: ACCOUNT, ...said }), client);
  return { all: () => kept.labels, indexed, refused };
}

const toasts = () => toastQueue.visibleToasts.map(({ content }) => content);

/** Goes back to before the prompt; `copy` is what the bridge answers with. */
async function rewindTo(tabId: string, copy: string | null = COPY): Promise<void> {
  const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
  answer(tabId, copy);
  expect(await done).toBe('done');
  await vi.waitFor(() => expect(toasts()).toHaveLength(1));
}

beforeEach(() => {
  vi.mocked(send).mockClear();
  vi.mocked(logChatTab).mockClear();
});

afterEach(() => {
  for (const id of Object.keys(terminal().tabs)) {
    terminal().closeTab(id);
    forgetHistory(id);
    useChatStore.getState().remove(id);
    releaseChatHost(id);
  }
  useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
  toastQueue.clear();
});

describe('branch', () => {
  it('rewinds in place: the copy takes the tab’s spot, with the prompt and the draft in its box', async () => {
    const tabId = openChat();
    const order = terminal().order[1] ?? [];
    const files = [{ id: 'f-1', name: 'notes.pdf', file: new Blob(['pdf']) }];
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', {
      text: 'half written',
      images: [],
      files,
    });
    expect(vi.mocked(send).mock.calls.at(-1)?.[1]).toMatchObject({
      type: 'copy_session',
      id: SESSION,
      at: PROMPT,
      mode: 'before',
    });
    answer(tabId, COPY, 2);
    expect(await done).toBe('done');
    const now = terminal().order[1] ?? [];
    expect(now).toHaveLength(order.length);
    expect(now.indexOf(tabId)).toBe(-1);
    const opened = now[order.indexOf(tabId)] as string;
    expect(terminal().tabs[opened]).toMatchObject({ chat: true, resume: COPY, cwd: '/work' });
    expect(terminal().active[1]).toBe(opened);
    expect(takeHandover(opened)).toEqual({
      text: 'fix the login\n\nhalf written',
      saved: { session: SESSION, ref: PROMPT, count: 2 },
      waiting: [],
      files,
    });
    expect(takeHandover(opened)).toBeNull();
  });

  it('forks beside the tab and leaves it as it was', async () => {
    const tabId = openChat();
    const done = branch(tabId, { at: null, mode: 'all' }, 'fork', 'reply', null);
    answer(tabId, COPY);
    expect(await done).toBe('done');
    const order = terminal().order[1] ?? [];
    expect(order[order.indexOf(tabId) + 1]).toSatisfy(
      (id: string) => terminal().tabs[id]?.resume === COPY,
    );
    expect(terminal().tabs[tabId]).toBeDefined();
    // A fork from a reply carries on after it: nothing to put back in the box.
    expect(takeHandover(order[order.indexOf(tabId) + 1] as string)).toBeNull();
  });

  it.each(['default', 'acceptEdits', 'plan', 'auto', 'bypass'] as const)(
    'goes on in the mode it was in when rewound: %s',
    async (mode) => {
      const tabId = openChat();
      patchChat(tabId, { mode });
      const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null, 'edit');
      answer(tabId, COPY);
      expect(await done).toBe('done');
      expect(terminal().tabs[terminal().active[1] as string]).toMatchObject({ resume: COPY, mode });
    },
  );

  it('goes on in the mode it was being switched to when rewound', async () => {
    const tabId = openChat();
    // Leaving full access, `claude` starts again first: the mode changes only then.
    patchChat(tabId, { mode: 'bypass', switchingMode: 'default' });
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null, 'edit');
    answer(tabId, COPY);
    expect(await done).toBe('done');
    const opened = terminal().tabs[terminal().active[1] as string];
    expect(opened).toMatchObject({ resume: COPY, mode: 'default' });
  });

  it("goes on in the tab's mode while the conversation's own is not known", async () => {
    const tabId = openChat();
    patchChat(tabId, { mode: 'default', isModeKnown: false });
    const forked = async () => {
      const done = branch(tabId, { at: null, mode: 'all' }, 'fork', 'reply', null);
      answer(tabId, COPY);
      expect(await done).toBe('done');
      return terminal().tabs[terminal().active[1] as string];
    };
    expect(await forked()).not.toHaveProperty('mode');
    useTerminalStore.setState((state) => ({
      tabs: { ...state.tabs, [tabId]: { ...(state.tabs[tabId] as TerminalTab), mode: 'plan' } },
    }));
    expect(await forked()).toMatchObject({ resume: COPY, mode: 'plan' });
  });

  it('forks into the mode it is in, but never into full access', async () => {
    const tabId = openChat();
    const forked = async () => {
      const done = branch(tabId, { at: null, mode: 'all' }, 'fork', 'reply', null);
      answer(tabId, COPY);
      expect(await done).toBe('done');
      return terminal().tabs[terminal().active[1] as string];
    };
    patchChat(tabId, { mode: 'plan' });
    expect(await forked()).toMatchObject({ resume: COPY, mode: 'plan' });
    // None of its own: it starts in the mode its folder keeps.
    patchChat(tabId, { mode: 'bypass' });
    expect(await forked()).not.toHaveProperty('mode');
  });

  it('starts afresh when nothing came before the prompt', async () => {
    const tabId = openChat();
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
    answer(tabId, null);
    expect(await done).toBe('done');
    const opened = terminal().active[1] as string;
    expect(terminal().tabs[opened]?.resume).toBeUndefined();
    expect(takeHandover(opened)?.text).toBe('fix the login');
  });

  it('starts afresh in the managed worktree the session is in, and resumes a copy as it is', async () => {
    const tabId = openChat();
    patchChat(tabId, {
      worktree: {
        path: '/work/.claude/worktrees/fix-login',
        name: 'fix-login',
        branch: 'worktree-fix-login',
        isManaged: true,
        changes: 0,
        insertions: 0,
        deletions: 0,
        ahead: 0,
      },
    });
    const fresh = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null);
    answer(tabId, null);
    expect(await fresh).toBe('done');
    expect(terminal().tabs[terminal().active[1] as string]?.worktree).toEqual({
      name: 'fix-login',
      base: 'fresh',
      setsBase: false,
      isExisting: true,
    });

    const copied = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null);
    answer(tabId, COPY);
    expect(await copied).toBe('done');
    // `claude --resume` takes the copy back to its worktree by itself.
    expect(terminal().tabs[terminal().active[1] as string]).toMatchObject({ resume: COPY });
    expect(terminal().tabs[terminal().active[1] as string]).not.toHaveProperty('worktree');
  });

  it('leaves the box empty when forking from a reply, though the copy stops at the next prompt', async () => {
    const tabId = openChat();
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'reply', null);
    answer(tabId, COPY);
    expect(await done).toBe('done');
    expect(takeHandover(terminal().active[1] as string)).toBeNull();
  });

  it('changes nothing when the copy fails', async () => {
    const tabId = openChat();
    const order = [...(terminal().order[1] ?? [])];
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
    receiveHistory(tabId, { type: 'history_failed', requestId: lastCommand().requestId });
    expect(await done).toBe('failed');
    expect(terminal().order[1]).toEqual(order);
  });

  it('does nothing while a turn runs, or twice at once', async () => {
    const tabId = openChat();
    const first = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null);
    expect(await branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null)).toBe(
      'busy',
    );
    answer(tabId, COPY);
    await first;
    setRunning(tabId, true);
    vi.mocked(send).mockClear();
    expect(await branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null)).toBe(
      'failed',
    );
    expect(send).not.toHaveBeenCalled();
  });

  it('does nothing while a prompt handed over waits for its turn', async () => {
    const tabId = openChat();
    patchChat(tabId, { awaitingTurn: true });
    expect(await branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null)).toBe(
      'failed',
    );
    expect(send).not.toHaveBeenCalled();
  });
});

describe('with an agent that copies conversations itself', () => {
  const opened = () => terminal().tabs[terminal().active[1] as string];

  it('forks while a turn runs, before a message and all of it, and goes on with that agent', async () => {
    const tabId = openCodex();
    setRunning(tabId, true);
    for (const point of [
      { at: PROMPT, mode: 'before' },
      { at: null, mode: 'all' },
    ] as const) {
      const done = branch(tabId, point, 'fork', 'reply', null);
      expect(vi.mocked(send).mock.calls.at(-1)?.[1]).toMatchObject({
        type: 'copy_session',
        id: SESSION,
        ...point,
      });
      answer(tabId, COPY);
      expect(await done).toBe('done');
      expect(opened()).toMatchObject({ resume: COPY, provider: 'codex' });
    }
    expect(terminal().tabs[tabId]).toBeDefined();
  });

  it('does not go back while one runs', async () => {
    const tabId = openCodex();
    setRunning(tabId, true);
    const back = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
    expect(await back).toBe('failed');
    expect(send).not.toHaveBeenCalled();
  });

  it('goes back in place, afresh with the same agent when nothing came before', async () => {
    for (const copy of [COPY, null]) {
      const tabId = openCodex();
      const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
      answer(tabId, copy, 2);
      expect(await done).toBe('done');
      expect(opened()?.provider).toBe('codex');
      expect(opened()?.resume).toBe(copy ?? undefined);
      // Its pictures are asked for by the turn that the message opened.
      expect(takeHandover(opened()?.id ?? '')).toMatchObject({
        text: 'fix the login',
        saved: { session: SESSION, ref: PROMPT, count: 2 },
      });
    }
  });

  it('is still the sub-session its parent knows, gone back in to its first message', async () => {
    followSubSessions();
    const link = { parent: OTHER, title: '修正登入', at: 1 };
    keepLink(SESSION, link);
    const tabId = openCodex();
    await rewindTo(tabId, null);
    const id = opened()?.id ?? '';
    expect(terminal().tabs[id]).not.toHaveProperty('newSession');
    for (const session of [STAND_IN, NAMED]) {
      goesBy(id, session);
      expect(sessionTabOf(1, SESSION)).toBe(id);
    }
    expect(useSubSessionStore.getState().links).toEqual({
      [SESSION]: link,
      [NAMED]: { ...link, at: expect.any(Number), id: SESSION },
    });
  });

  it('goes on planning in one that ends at a plan, whatever the work went on in', async () => {
    const point = { at: PROMPT, mode: 'before', isPlan: true } as const;
    for (const kind of ['rewind', 'fork'] as const) {
      const tabId = openCodex();
      patchChat(tabId, { mode: 'bypass' });
      const done = branch(tabId, point, kind, 'prompt', null);
      expect(lastCommand()).toMatchObject({ type: 'copy_session', at: PROMPT, mode: 'before' });
      expect(lastCommand()).not.toHaveProperty('isPlan');
      answer(tabId, COPY, 0, '');
      expect(await done).toBe('done');
      expect(opened()).toMatchObject({ resume: COPY, provider: 'codex', mode: 'plan' });
      expect(takeHandover(opened()?.id ?? '')?.text ?? '').toBe('');
    }
  });
});

describe('the conversation a rewind leaves', () => {
  const MARKED = {
    title: '已倒回',
    description: '原本的對話還在列表上，名稱前面加了「倒回前」。',
    tone: 'success',
    // Send stays in reach: the message is back in the box.
    leavesBoxFree: true,
  };
  const KEPT = { ...MARKED, description: '原本的對話還在列表上。' };

  function openNamed(): string {
    const tabId = openChat();
    patchChat(tabId, { title: '修正登入' });
    return tabId;
  }

  it('is marked by the name the list gave it, and the copy keeps that name by itself', async () => {
    const tabId = openNamed();
    const labels = keepLabels(tabId);
    patchChat(tabId, { cliTitle: { session: SESSION, title: '修好登入逾時', isCustom: false } });
    await rewindTo(tabId);
    expect(labels.all()).toEqual([
      { session: SESSION, title: '（倒回前）修好登入逾時', pinned: false },
    ]);
    expect(toasts()).toEqual([MARKED]);
  });

  it('is marked by the name only the list knows, such as one given in a terminal', async () => {
    const tabId = openNamed();
    const labels = keepLabels(tabId);
    labels.indexed.push(
      { session: OTHER, title: '別的對話', isTitleCustom: true },
      { session: SESSION, title: '登入重做', isTitleCustom: true, prompt: '修正登入' },
    );
    await rewindTo(tabId);
    expect(labels.all()).toEqual([
      { session: SESSION, title: '（倒回前）登入重做', pinned: false },
    ]);
  });

  it('is marked by its tab’s words while the list cannot be read', async () => {
    const tabId = openNamed();
    const labels = keepLabels(tabId);
    labels.refused.add('conversations.index');
    await rewindTo(tabId);
    expect(labels.all()).toEqual([
      { session: SESSION, title: '（倒回前）修正登入', pinned: false },
    ]);
    expect(toasts()).toEqual([MARKED]);
  });

  it('is numbered when the list already has that name', async () => {
    const first = '（倒回前）修正登入';
    const tabId = openNamed();
    const labels = keepLabels(tabId, { session: OTHER, title: first, pinned: false });
    await rewindTo(tabId);
    expect(labels.all().find(({ session }) => session === SESSION)?.title).toBe(
      '（倒回前 2）修正登入',
    );
    toastQueue.clear();

    const again = openNamed();
    const more = keepLabels(
      again,
      { session: OTHER, title: first, pinned: false },
      { session: PROMPT, title: '（倒回前 2）修正登入', pinned: false },
    );
    await rewindTo(again);
    expect(more.all().find(({ session }) => session === SESSION)?.title).toBe(
      '（倒回前 3）修正登入',
    );
  });

  it('is marked once, however often it is gone back in', async () => {
    const tabId = openNamed();
    const own = { session: SESSION, title: '（倒回前）修正登入', pinned: false };
    const labels = keepLabels(tabId, own);
    await rewindTo(tabId);
    // The copy goes by the same name without the mark, which it has by itself.
    expect(labels.all()).toEqual([own]);
    expect(toasts()).toEqual([MARKED]);
  });

  it('hands the person’s own title and the pin on to the copy', async () => {
    const tabId = openNamed();
    const labels = keepLabels(
      tabId,
      { session: SESSION, title: '我的專案', pinned: true },
      { session: OTHER, pinned: true },
    );
    await rewindTo(tabId);
    expect(labels.all()).toEqual([
      { session: OTHER, pinned: true },
      { session: COPY, title: '我的專案', pinned: true },
      { session: SESSION, title: '（倒回前）我的專案', pinned: false },
    ]);
  });

  it('hands on the person’s own title without the mark an earlier rewind gave it', async () => {
    const tabId = openNamed();
    const labels = keepLabels(tabId, {
      session: SESSION,
      title: '（倒回前 2）我的專案',
      pinned: false,
    });
    await rewindTo(tabId);
    expect(labels.all()).toEqual([
      { session: SESSION, title: '（倒回前 2）我的專案', pinned: false },
      { session: COPY, title: '我的專案', pinned: false },
    ]);
  });

  it('hands them on to a conversation that starts afresh, too', async () => {
    const tabId = openNamed();
    const labels = keepLabels(tabId, { session: SESSION, title: '我的專案', pinned: true });
    await rewindTo(tabId, null);
    const fresh = terminal().tabs[terminal().active[1] as string]?.newSession;
    expect(labels.all()).toEqual([
      { session: fresh, title: '我的專案', pinned: true },
      { session: SESSION, title: '（倒回前）我的專案', pinned: false },
    ]);
  });

  it('hands them on once its agent named the new one, and is marked before that', async () => {
    const tabId = openCodex();
    const labels = keepLabels(tabId, { session: SESSION, title: '我的專案', pinned: true });
    await rewindTo(tabId, null);
    const fresh = terminal().active[1] as string;
    const marked = { session: SESSION, title: '（倒回前）我的專案', pinned: true };
    expect(labels.all()).toEqual([marked]);
    expect(toasts()).toEqual([MARKED]);

    // It may still fail to start: a stand-in is no conversation yet.
    goesBy(fresh, STAND_IN);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(labels.all()).toEqual([marked]);

    goesBy(fresh, NAMED);
    await vi.waitFor(() =>
      expect(labels.all()).toEqual([
        { session: NAMED, title: '我的專案', pinned: true },
        { ...marked, pinned: false },
      ]),
    );
    expect(toasts()).toEqual([MARKED]);
  });

  it('keeps its title and its pin when the new one never got going', async () => {
    const tabId = openCodex();
    const labels = keepLabels(tabId, { session: SESSION, title: '我的專案', pinned: true });
    await rewindTo(tabId, null);
    const fresh = terminal().active[1] as string;
    goesBy(fresh, STAND_IN);
    terminal().updateTab(fresh, { phase: 'failed' });
    terminal().closeTab(fresh);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(labels.all()).toEqual([{ session: SESSION, title: '（倒回前）我的專案', pinned: true }]);
  });

  it('is rewound all the same when it could not be renamed, and the toast claims no mark', async () => {
    const tabId = openNamed();
    const labels = keepLabels(tabId, { session: SESSION, title: '我的專案', pinned: true });
    labels.refused.add('conversations.rename');
    await rewindTo(tabId);
    expect(terminal().tabs[tabId]).toBeUndefined();
    expect(terminal().tabs[terminal().active[1] as string]).toMatchObject({ resume: COPY });
    expect(toasts()).toEqual([KEPT]);
    // The pin does not hang on the name.
    expect(labels.all()).toEqual([
      { session: COPY, pinned: true },
      { session: SESSION, title: '我的專案', pinned: false },
    ]);
  });

  it('keeps its pin when the copy could not be pinned', async () => {
    const tabId = openNamed();
    const labels = keepLabels(tabId, { session: SESSION, pinned: true });
    labels.refused.add(`conversations.pin ${COPY}`);
    await rewindTo(tabId);
    expect(labels.all()).toEqual([{ session: SESSION, title: '（倒回前）修正登入', pinned: true }]);
  });

  it('is rewound all the same when the background service does not answer', async () => {
    const tabId = openNamed();
    keepLabels(tabId).refused.add('conversations.labels');
    await rewindTo(tabId);
    expect(terminal().tabs[tabId]).toBeUndefined();
    expect(toasts()).toEqual([KEPT]);
  });

  it('does not hold the rewind up while the background service takes its time', async () => {
    const tabId = openNamed();
    const client = { call: () => new Promise(() => {}) } as unknown as HostClient;
    holdChatHost(tabId, chatHostOf('host', { instance: ACCOUNT }), client);
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
    answer(tabId, COPY);
    expect(await done).toBe('done');
    expect(terminal().tabs[tabId]).toBeUndefined();
    expect(toasts()).toEqual([]);
  });

  it('is left alone, without a word, by a fork and by a copy that failed', async () => {
    const own = { session: SESSION, title: '我的專案', pinned: true };
    const tabId = openNamed();
    const labels = keepLabels(tabId, own);
    for (const from of ['prompt', 'reply'] as const) {
      const fork = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', from, null);
      answer(tabId, COPY);
      expect(await fork).toBe('done');
    }
    const failed = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
    receiveHistory(tabId, { type: 'history_failed', requestId: lastCommand().requestId });
    expect(await failed).toBe('failed');
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(labels.all()).toEqual([own]);
    expect(toasts()).toEqual([]);
  });
});

describe('what gui.log hears of a copy', () => {
  it('is the button that asked and nothing of the conversation', async () => {
    const tabId = openChat();
    patchChat(tabId, { title: '修正登入' });
    const fork = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null);
    answer(tabId, COPY);
    await fork;
    const failed = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
    receiveHistory(tabId, { type: 'history_failed', requestId: lastCommand().requestId });
    await failed;
    const edit = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null, 'edit');
    answer(tabId, COPY);
    await edit;
    expect(vi.mocked(logChatTab).mock.calls).toEqual([
      [tabId, "a chat tab's session was copied", { button: 'fork' }],
      [tabId, "a chat tab's session copy failed", { button: 'rewind' }],
      [tabId, "a chat tab's session was copied", { button: 'edit' }],
    ]);
  });
});

describe('pointAfter', () => {
  const user = (id: string, ref?: string): ChatItem => ({
    kind: 'user',
    id,
    text: id,
    images: [],
    ...(ref ? { ref } : {}),
  });
  const reply = (id: string): ChatItem => ({ kind: 'assistant', id, text: id });

  it('forks from a reply up to the next prompt', () => {
    expect(pointAfter([user('a', 'r1'), reply('b'), user('c', 'r2')], 'b')).toEqual({
      at: 'r2',
      mode: 'before',
    });
  });

  it('forks from a plan up to the yes to it, and says that it was one', () => {
    const yes: ChatItem = {
      kind: 'notice',
      id: 'y',
      code: 'codex_plan_go_ahead',
      detail: '',
      params: { ref: 'r2' },
    };
    const items = [user('a', 'r1'), reply('plan'), yes, reply('b'), user('c', 'r3')];
    expect(pointAfter(items, 'plan')).toEqual({ at: 'r2', mode: 'before', isPlan: true });
    expect(pointAfter(items, 'b')).toEqual({ at: 'r3', mode: 'before' });
  });

  it('takes everything after the last reply', () => {
    expect(pointAfter([user('a', 'r1'), reply('b')], 'b')).toEqual({ at: null, mode: 'all' });
  });

  it('waits while the next prompt has no place in the file yet', () => {
    expect(pointAfter([reply('b'), user('c')], 'b')).toBeNull();
    expect(pointAfter([reply('b')], 'gone')).toBeNull();
  });
});

describe('joinDraft', () => {
  it('puts what was waiting in the box after the prompt, and nothing for nothing', () => {
    expect(joinDraft('prompt', 'draft')).toBe('prompt\n\ndraft');
    expect(joinDraft('prompt', '  ')).toBe('prompt');
    expect(joinDraft('', 'draft')).toBe('draft');
  });
});
