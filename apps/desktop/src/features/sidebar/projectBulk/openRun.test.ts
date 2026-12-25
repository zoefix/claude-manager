import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { forgetChat } from '@/features/claudeChat/chatTabs';
import { showChat } from '@/features/claudeChat/chatTestKit';
import { readDraft, setDraftText, useDraftStore } from '@/features/claudeChat/draft/draftStore';
import { saidProvider } from '@/features/claudeChat/provider';
import { holdChatHost, releaseChatHost } from '@/features/terminal/chatHosts';
import { fakeClient, liveHost } from '@/features/terminal/heldTestKit';
import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import type { ChatHostRoleState, ChatHostWait, ErrorCode, Provider } from '@/ipc/types';
import {
  type OpenEnd,
  type OpenItem,
  type OpenTools,
  openMany,
  stopOpening,
  useOpenRuns,
} from './openRun';
import { ACCOUNT_LAG_MS, QUIET_MS, UP_WITHIN_MS } from './tabStart';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (tabId: string) => forgetChat(tabId),
}));

const FOLDER = '/work/app';
const subject = { instance: 'work', slot: 1, project: FOLDER, name: 'app' };
const terminal = () => useTerminalStore.getState();
const order = () => terminal().order[1] ?? [];
const run = () => useOpenRuns.getState().runs.work ?? null;

const items = (count: number): OpenItem[] =>
  Array.from({ length: count }, (_, index) => ({
    session: `s${index}`,
    title: `Conversation ${index}`,
    path: FOLDER,
    tabId: null,
    takesOver: false,
  }));

/** One with each of `agents`, in this order. */
const itemsWith = (...agents: Provider[]): OpenItem[] =>
  items(agents.length).map((item, index) => ({ ...item, ...saidProvider(agents[index]) }));

const tools = (patch: Partial<OpenTools> = {}): OpenTools => ({
  shortOf: async () => null,
  accountState: () => 'running',
  isSettingUp: () => false,
  troubleWith: () => null,
  onAccountChange: () => () => {},
  ...patch,
});

/** The tab that takes `session` up, if it was opened. */
const tabFor = (session: string) =>
  order().find((id) => terminal().tabs[id]?.resume === session) ?? null;
const opened = () => order().flatMap((id) => terminal().tabs[id]?.resume ?? []);

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);
const settle = () => pass(0);
async function comesUp(session: string) {
  const id = tabFor(session) as string;
  terminal().updateTab(id, { phase: 'ready' });
  showChat(id);
  await settle();
}
async function fails(session: string, code: ErrorCode = 'internal') {
  const error = apiError(code, 'it could not start');
  terminal().updateTab(tabFor(session) as string, { phase: 'failed', error });
  await settle();
}
/** Its tab ends, and says nothing of why. */
async function exits(session: string) {
  terminal().updateTab(tabFor(session) as string, { phase: 'exited' });
  await settle();
}

/** What the background service says of the program of the tab that takes `session` up. */
async function programIs(session: string, state: ChatHostRoleState, waitsFor?: ChatHostWait) {
  const id = tabFor(session) as string;
  const host = liveHost({ id }, { engine: 'daemon' });
  if (!host.terminal) throw new Error('it has a terminal');
  const program = { ...host.terminal, state, ...(waitsFor ? { waitsFor } : {}) };
  holdChatHost(id, { ...host, terminal: program }, fakeClient().client);
  await settle();
}

/** The same of the link with Codex, which has no terminal. */
async function linkIs(session: string, state: ChatHostRoleState) {
  const id = tabFor(session) as string;
  const bridge = { state, first: 0, next: 0, size: null, hasViewer: false };
  const said = { engine: 'daemon', provider: 'codex', terminal: null, bridge } as const;
  holdChatHost(id, liveHost({ id }, said), fakeClient().client);
  await settle();
}

/** An account whose every change is heard, as the background service's events are. */
function accountIn(first: ReturnType<OpenTools['accountState']>) {
  const listeners = new Set<() => void>();
  /** `isSettingUp`: it gets the program of that agent, or of each. */
  const now = { state: first, isSettingUp: false as boolean | Provider };
  return {
    tools: tools({
      accountState: () => now.state,
      isSettingUp: (agent) => now.isSettingUp === true || now.isSettingUp === agent,
      onAccountChange: (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
    }),
    async becomes(state: typeof first, { isSettingUp = false as boolean | Provider } = {}) {
      Object.assign(now, { state, isSettingUp });
      for (const listener of [...listeners]) listener();
      await settle();
    },
  };
}

function start(list: readonly OpenItem[], given: OpenTools = tools()) {
  const result: { end: OpenEnd | null } = { end: null };
  void openMany(subject, list, given).then((end) => {
    result.end = end;
  });
  return result;
}

afterEach(() => {
  stopOpening('work');
  for (const id of order()) releaseChatHost(id);
  terminal().closeAll();
  useChatStore.setState({ chats: {} });
  useDraftStore.setState({ drafts: {} });
  useOpenRuns.setState({ runs: {} });
  vi.useRealTimers();
});

describe('opening a folder’s conversations', () => {
  it('starts two at a time, each next one as one is open, and says how far it got', async () => {
    vi.useFakeTimers();
    const result = start(items(4));
    await settle();
    expect(opened()).toEqual(['s0', 's1']);
    expect(run()).toMatchObject({ phase: 'opening', total: 4, done: 0 });
    await comesUp('s1');
    expect(opened()).toEqual(['s0', 's1', 's2']);
    expect(run()?.done).toBe(1);
    await comesUp('s0');
    await comesUp('s2');
    await comesUp('s3');
    expect(result.end).toEqual({ opened: 4, failed: [], left: 0, stop: null });
    expect(run()).toBeNull();
  });

  it('leaves the conversation on screen where it is', async () => {
    vi.useFakeTimers();
    const shown = terminal().openTab(1, 'claude', FOLDER, { chat: true });
    start(items(3));
    await settle();
    await comesUp('s0');
    expect(opened()).toHaveLength(3);
    expect(terminal().active[1]).toBe(shown);
  });

  it('shows the first when nothing was on screen, and stays there', async () => {
    vi.useFakeTimers();
    start(items(3));
    await settle();
    const first = tabFor('s0');
    expect(terminal().active[1]).toBe(first);
    await comesUp('s1');
    await comesUp('s0');
    expect(terminal().active[1]).toBe(first);
  });

  it('takes an ended tab up where it was, with what was written in its box', async () => {
    vi.useFakeTimers();
    const before = terminal().openTab(1, 'claude', FOLDER, { chat: true });
    const ended = terminal().openTab(1, 'claude', FOLDER, { chat: true, resume: 's0' });
    const after = terminal().openTab(1, 'claude', FOLDER, { chat: true });
    terminal().updateTab(ended, { phase: 'exited' });
    setDraftText(ended, 'half a sentence');
    start(items(1).map((item) => ({ ...item, tabId: ended })));
    await settle();
    const taken = tabFor('s0') as string;
    expect(order()).toEqual([before, taken, after]);
    expect(readDraft(taken).text).toBe('half a sentence');
    expect(terminal().active[1]).toBe(after);
  });

  it('goes past one that is running by then, and one closed while it starts', async () => {
    vi.useFakeTimers();
    terminal().openTab(1, 'claude', FOLDER, { chat: true, resume: 's0' });
    const result = start(items(3));
    await settle();
    expect(opened()).toEqual(['s0', 's1', 's2']);
    closeTab(tabFor('s1') as string);
    await comesUp('s2');
    expect(result.end).toEqual({ opened: 1, failed: [], left: 0, stop: null });
  });

  it('counts one whose chat says nothing for a while as open', async () => {
    vi.useFakeTimers();
    const result = start(items(1));
    await settle();
    terminal().updateTab(tabFor('s0') as string, { phase: 'ready' });
    await vi.advanceTimersByTimeAsync(QUIET_MS - 1);
    expect(result.end).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(result.end?.opened).toBe(1);
  });
});

describe('when not all of them open', () => {
  it('goes on past one that fails, and names it at the end', async () => {
    vi.useFakeTimers();
    const result = start(items(3));
    await settle();
    await fails('s0');
    const broken = tabFor('s0');
    await comesUp('s1');
    await comesUp('s2');
    expect(result.end).toEqual({
      opened: 2,
      failed: [{ session: 's0', title: 'Conversation 0', tabId: broken }],
      left: 0,
      stop: null,
    });
    // It stays, to say why.
    expect(terminal().tabs[broken as string]?.phase).toBe('failed');
  });

  it('opens no more once the person stops it; what is starting goes on', async () => {
    vi.useFakeTimers();
    const result = start(items(5));
    await settle();
    await comesUp('s0');
    expect(opened()).toHaveLength(3);
    stopOpening('work');
    await settle();
    expect(result.end).toEqual({ opened: 3, failed: [], left: 2, stop: { kind: 'person' } });
    expect(run()).toBeNull();
    await comesUp('s1');
    expect(opened()).toHaveLength(3);
    expect(run()).toBeNull();
  });

  it('stops before the one there is no memory for', async () => {
    vi.useFakeTimers();
    const shortOf = vi.fn(async () => (order().length >= 3 ? ('computer' as const) : null));
    const result = start(items(5), tools({ shortOf }));
    await settle();
    await comesUp('s0');
    await comesUp('s1');
    await comesUp('s2');
    expect(opened()).toEqual(['s0', 's1', 's2']);
    expect(result.end).toEqual({
      opened: 3,
      failed: [],
      left: 2,
      stop: { kind: 'memory', of: 'computer' },
    });
  });

  it('waits while memory is short only for what the latest ones may yet take', async () => {
    vi.useFakeTimers();
    // Room for the one that started, not for what it may still take beside another.
    const shortOf = vi.fn(async (growing: number) => (growing > 0 ? ('account' as const) : null));
    const result = start(items(2), tools({ shortOf }));
    await settle();
    await comesUp('s0');
    expect(opened()).toEqual(['s0']);
    expect(result.end).toBeNull();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(opened()).toEqual(['s0', 's1']);
    await comesUp('s1');
    expect(result.end).toEqual({ opened: 2, failed: [], left: 0, stop: null });
  });

  it('stops at the first the account has no room for, and leaves no empty tab of it', async () => {
    vi.useFakeTimers();
    const result = start(items(4));
    await settle();
    await comesUp('s0');
    await fails('s1', 'chat_limit_reached');
    await comesUp('s2');
    expect(opened()).toEqual(['s0', 's2']);
    expect(result.end).toMatchObject({ opened: 2, failed: [], left: 2 });
    expect(result.end?.stop).toMatchObject({
      kind: 'refused',
      error: { code: 'chat_limit_reached' },
    });
  });

  it('counts one as open once its program runs, not while it may still be refused', async () => {
    vi.useFakeTimers();
    const result = start(items(1));
    await settle();
    await programIs('s0', { kind: 'starting' });
    // The pane watches the terminal, and the chat is there, from before the program runs.
    await comesUp('s0');
    await vi.advanceTimersByTimeAsync(QUIET_MS);
    expect(result.end).toBeNull();
    expect(run()?.done).toBe(0);
    await programIs('s0', { kind: 'running' });
    expect(result.end).toEqual({ opened: 1, failed: [], left: 0, stop: null });
  });

  it('stops at the first the account’s sign-in keeps back, and says why', async () => {
    vi.useFakeTimers();
    const result = start(items(5));
    await settle();
    for (const session of ['s0', 's1']) {
      await programIs(session, { kind: 'starting' });
      await comesUp(session);
    }
    expect(opened()).toEqual(['s0', 's1']);
    const error = apiError('engine_signed_out', 'nobody is signed in there', { engine: 'cli' });
    await programIs('s0', { kind: 'failed', error });
    await programIs('s1', { kind: 'failed', error });
    expect(opened()).toEqual(['s0', 's1']);
    expect(result.end).toEqual({
      opened: 0,
      failed: [],
      left: 5,
      stop: { kind: 'refused', error },
    });
    // They stay, to sign in from.
    expect(order()).toHaveLength(2);
  });

  it('stops once the background service is away, instead of filling the tabs with failures', async () => {
    vi.useFakeTimers();
    const result = start(items(6));
    await settle();
    await comesUp('s0');
    expect(opened()).toEqual(['s0', 's1', 's2']);
    await fails('s1', 'disconnected');
    await fails('s2', 'disconnected');
    expect(opened()).toEqual(['s0', 's1', 's2']);
    expect(result.end).toMatchObject({
      opened: 1,
      failed: [],
      left: 5,
      stop: { kind: 'refused', error: { code: 'disconnected' } },
    });
    // Their tabs stay, to go on in once it is back.
    expect(order()).toHaveLength(3);
  });

  it('says once that the account stopped, not that each of them failed', async () => {
    vi.useFakeTimers();
    let state: ReturnType<OpenTools['accountState']> = 'running';
    const result = start(items(4), tools({ accountState: () => state }));
    await settle();
    state = 'down';
    terminal().updateTab(tabFor('s0') as string, { phase: 'exited' });
    terminal().updateTab(tabFor('s1') as string, { phase: 'exited' });
    await settle();
    expect(result.end).toEqual({ opened: 0, failed: [], left: 4, stop: { kind: 'accountDown' } });
  });

  it('says that an account that broke down stopped, not that it never came up', async () => {
    vi.useFakeTimers();
    let state: ReturnType<OpenTools['accountState']> = 'running';
    const ends = (session: string) =>
      terminal().updateTab(tabFor(session) as string, { phase: 'exited' });
    const ranBefore = start(items(4), tools({ accountState: () => state }));
    await settle();
    state = 'failed';
    ends('s0');
    ends('s1');
    await settle();
    expect(ranBefore.end).toMatchObject({ opened: 0, left: 4, stop: { kind: 'accountDown' } });

    terminal().closeAll();
    state = 'starting';
    const cameUpForThem = start(items(2), tools({ accountState: () => state }));
    await settle();
    await comesUp('s0');
    state = 'failed';
    ends('s1');
    await settle();
    expect(cameUpForThem.end).toMatchObject({ opened: 1, left: 1, stop: { kind: 'accountDown' } });
  });

  it('tries no other when the account would not start, though it hears so only after the tab', async () => {
    vi.useFakeTimers();
    let state: ReturnType<OpenTools['accountState']> = 'down';
    let looks = 0;
    const shortOf = async () => {
      looks += 1;
      if (looks === 3) state = 'failed';
      return null;
    };
    const result = start(items(4), tools({ accountState: () => state, shortOf }));
    await settle();
    expect(opened()).toEqual(['s0', 's1']);
    state = 'starting';
    await exits('s0');
    await pass(ACCOUNT_LAG_MS);
    expect(opened()).toEqual(['s0', 's1']);
    await exits('s1');
    expect(result.end).toMatchObject({ opened: 0, left: 3, stop: { kind: 'accountFailed' } });
  });

  it('never calls a start that was called off one that failed', async () => {
    vi.useFakeTimers();
    let state: ReturnType<OpenTools['accountState']> = 'failed';
    const result = start(items(4), tools({ accountState: () => state }));
    await settle();
    // What an earlier start came to keeps none of them from having theirs.
    expect(opened()).toEqual(['s0', 's1']);
    state = 'starting';
    await settle();
    state = 'down';
    terminal().updateTab(tabFor('s0') as string, { phase: 'exited' });
    terminal().updateTab(tabFor('s1') as string, { phase: 'exited' });
    await settle();
    expect(result.end).toEqual({ opened: 0, failed: [], left: 4, stop: { kind: 'accountDown' } });
  });

  it('says once that a start was called off, though the tabs hear of it first', async () => {
    vi.useFakeTimers();
    const account = accountIn('starting');
    const result = start(items(4), account.tools);
    await settle();
    await exits('s0');
    await exits('s1');
    // Another one would start the account again.
    expect(opened()).toEqual(['s0', 's1']);
    await account.becomes('down');
    expect(opened()).toEqual(['s0', 's1']);
    expect(result.end).toEqual({ opened: 0, failed: [], left: 4, stop: { kind: 'accountDown' } });
  });

  it('says why the account would not start, though the tabs hear of it first', async () => {
    vi.useFakeTimers();
    const account = accountIn('starting');
    const result = start(items(4), account.tools);
    await settle();
    await fails('s0', 'proxy_timeout');
    await fails('s1', 'proxy_timeout');
    await account.becomes('failed');
    expect(result.end).toMatchObject({
      opened: 0,
      failed: [],
      left: 4,
      stop: { kind: 'refused', error: { code: 'proxy_timeout' } },
    });
  });

  it('goes on past one that fails while the account starts, a moment later', async () => {
    vi.useFakeTimers();
    const account = accountIn('starting');
    const result = start(items(3), account.tools);
    await settle();
    await fails('s0');
    await pass(ACCOUNT_LAG_MS - 1);
    expect(opened()).toEqual(['s0', 's1']);
    await pass(1);
    expect(opened()).toEqual(['s0', 's1', 's2']);
    await account.becomes('running');
    await comesUp('s1');
    await comesUp('s2');
    expect(result.end).toEqual({
      opened: 2,
      failed: [{ session: 's0', title: 'Conversation 0', tabId: tabFor('s0') }],
      left: 0,
      stop: null,
    });
  });

  it('counts one that just failed as not open when the person stops it', async () => {
    vi.useFakeTimers();
    const account = accountIn('starting');
    const result = start(items(3), account.tools);
    await settle();
    await fails('s0');
    stopOpening('work');
    await settle();
    expect(result.end).toEqual({ opened: 1, failed: [], left: 2, stop: { kind: 'person' } });
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe('when one does not come up', () => {
  it('goes on without it once its time is up, and names it at the end', async () => {
    vi.useFakeTimers();
    const result = start(items(4));
    await settle();
    await programIs('s0', { kind: 'starting' });
    await programIs('s1', { kind: 'starting' });
    await pass(UP_WITHIN_MS - 1);
    expect(opened()).toEqual(['s0', 's1']);
    await pass(1);
    expect(opened()).toEqual(['s0', 's1', 's2', 's3']);
    expect(run()?.done).toBe(2);
    await comesUp('s2');
    await comesUp('s3');
    expect(result.end).toEqual({
      opened: 2,
      failed: [
        { session: 's0', title: 'Conversation 0', tabId: tabFor('s0'), isSlow: true },
        { session: 's1', title: 'Conversation 1', tabId: tabFor('s1'), isSlow: true },
      ],
      left: 0,
      stop: null,
    });
    // They go on starting.
    expect(terminal().tabs[tabFor('s0') as string]?.phase).toBe('connecting');
  });

  it('counts one that came up after all as open, and only once', async () => {
    vi.useFakeTimers();
    const result = start(items(3));
    await settle();
    await programIs('s0', { kind: 'starting' });
    await comesUp('s1');
    await pass(UP_WITHIN_MS);
    expect(run()?.done).toBe(2);
    await programIs('s0', { kind: 'running' });
    await comesUp('s0');
    expect(run()?.done).toBe(2);
    await comesUp('s2');
    expect(result.end).toEqual({ opened: 3, failed: [], left: 0, stop: null });
  });

  it('counts one whose program runs as open, though its pane has yet to show it', async () => {
    vi.useFakeTimers();
    const result = start(items(2));
    await settle();
    await programIs('s0', { kind: 'running' });
    await pass(UP_WITHIN_MS);
    expect(run()?.done).toBe(1);
    // It did start, whatever ends it later.
    await exits('s0');
    await comesUp('s1');
    expect(result.end).toEqual({ opened: 2, failed: [], left: 0, stop: null });
  });

  it('counts no time while the account starts, or gets its Claude Code', async () => {
    vi.useFakeTimers();
    const account = accountIn('starting');
    const result = start(items(1), account.tools);
    await settle();
    await programIs('s0', { kind: 'starting' });
    await pass(2 * UP_WITHIN_MS);
    await account.becomes('running', { isSettingUp: true });
    await pass(2 * UP_WITHIN_MS);
    await account.becomes('running');
    await pass(UP_WITHIN_MS - 1);
    expect(result.end).toBeNull();
    await pass(1);
    expect(result.end?.failed).toMatchObject([{ session: 's0', isSlow: true }]);
  });

  it('counts no time while the account’s conversations are on their way', async () => {
    vi.useFakeTimers();
    const result = start(items(1));
    await settle();
    await programIs('s0', { kind: 'starting' }, 'conversations_moving');
    await pass(2 * UP_WITHIN_MS);
    await programIs('s0', { kind: 'starting' });
    await pass(UP_WITHIN_MS - 1);
    expect(result.end).toBeNull();
    await pass(1);
    expect(result.end?.failed).toMatchObject([{ session: 's0', isSlow: true }]);
  });

  it('counts no time while nothing starts it, as when another page shows', async () => {
    vi.useFakeTimers();
    const result = start(items(1));
    await pass(2 * UP_WITHIN_MS);
    await programIs('s0', { kind: 'starting' });
    await pass(UP_WITHIN_MS - 1);
    expect(result.end).toBeNull();
    await pass(1);
    expect(result.end?.failed).toMatchObject([{ session: 's0', isSlow: true }]);
  });

  it('says once that the account stopped, when no tab heard of it', async () => {
    vi.useFakeTimers();
    const account = accountIn('running');
    const result = start(items(3), account.tools);
    await settle();
    await programIs('s0', { kind: 'starting' });
    await programIs('s1', { kind: 'starting' });
    await account.becomes('down');
    await pass(UP_WITHIN_MS);
    expect(result.end).toEqual({ opened: 0, failed: [], left: 3, stop: { kind: 'accountDown' } });
  });

  it('leaves no timer behind once it is stopped, or the tabs are gone', async () => {
    vi.useFakeTimers();
    const bothStart = async () => {
      start(items(2));
      await settle();
      await programIs('s0', { kind: 'starting' });
      await programIs('s1', { kind: 'starting' });
      expect(vi.getTimerCount()).toBe(2);
    };
    await bothStart();
    stopOpening('work');
    await settle();
    expect(vi.getTimerCount()).toBe(0);
    terminal().closeAll();
    await bothStart();
    terminal().closeAll();
    await settle();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe('in a folder with conversations with either agent', () => {
  const refusal = (code: ErrorCode, agent: Provider) => ({
    error: expect.objectContaining({ code }),
    agent,
  });

  it.each<[Provider, Provider, ErrorCode]>([
    ['codex', 'claude', 'codex_signed_out'],
    ['codex', 'claude', 'codex_not_installed'],
    ['codex', 'claude', 'codex_settings_broken'],
    ['codex', 'claude', 'provider_missing'],
    ['claude', 'codex', 'engine_signed_out'],
    ['claude', 'codex', 'engine_sign_in_ended'],
    ['claude', 'codex', 'engine_not_authorized'],
    ['claude', 'codex', 'provider_missing'],
  ])('keeps back those with %s alone, and opens those with %s: %s', async (agent, other, code) => {
    vi.useFakeTimers();
    const result = start(itemsWith(agent, other, agent, other, agent));
    await settle();
    await fails('s0', code);
    expect(opened()).toEqual(['s0', 's1', 's3']);
    expect(run()).toMatchObject({ total: 5, done: 3 });
    await comesUp('s1');
    await comesUp('s3');
    expect(result.end).toEqual({
      opened: 2,
      failed: [],
      left: 3,
      stop: { kind: 'refused', ...refusal(code, agent) },
    });
    // It stays, to say what is the matter.
    expect(terminal().tabs[tabFor('s0') as string]?.phase).toBe('failed');
  });

  it('says what is the matter with each where neither starts', async () => {
    vi.useFakeTimers();
    const result = start(itemsWith('codex', 'claude', 'codex', 'claude', 'codex', 'claude'));
    await settle();
    await fails('s0', 'codex_signed_out');
    await fails('s1', 'engine_signed_out');
    await fails('s3', 'engine_signed_out');
    expect(opened()).toEqual(['s0', 's1', 's3']);
    expect(result.end).toEqual({
      opened: 0,
      failed: [],
      left: 6,
      stop: { kind: 'refused', ...refusal('codex_signed_out', 'codex') },
      also: [refusal('engine_signed_out', 'claude')],
    });
  });

  it('still says what was refused when something else stops the rest', async () => {
    vi.useFakeTimers();
    const shortOf = async () => (order().length >= 3 ? ('computer' as const) : null);
    const result = start(itemsWith('codex', 'claude', 'claude', 'claude'), tools({ shortOf }));
    await settle();
    await fails('s0', 'codex_signed_out');
    await comesUp('s1');
    await comesUp('s2');
    expect(result.end).toEqual({
      opened: 2,
      failed: [],
      left: 2,
      stop: { kind: 'memory', of: 'computer' },
      also: [refusal('codex_signed_out', 'codex')],
    });
  });

  it('stops for everybody where no other one would start either', async () => {
    vi.useFakeTimers();
    const result = start(itemsWith('codex', 'claude', 'codex', 'claude'));
    await settle();
    await fails('s0', 'chat_limit_reached');
    await comesUp('s1');
    expect(opened()).toEqual(['s1']);
    expect(result.end).toMatchObject({ opened: 1, left: 3, stop: { kind: 'refused' } });
    expect(result.end?.stop).not.toHaveProperty('agent');
  });

  it('goes on with Codex’s past the one that it alone did not open', async () => {
    vi.useFakeTimers();
    const result = start(itemsWith('codex', 'claude', 'codex'));
    await settle();
    await fails('s0', 'codex_server_failed');
    expect(opened()).toEqual(['s0', 's1', 's2']);
    await comesUp('s1');
    await comesUp('s2');
    expect(result.end).toMatchObject({ opened: 2, failed: [{ session: 's0' }], left: 0 });
    expect(result.end?.stop).toBeNull();
  });

  it('tries no more of Codex’s once the account says that it does not start at all', async () => {
    vi.useFakeTimers();
    const trouble = apiError('codex_server_failed', 'its service did not start');
    const troubleWith = (agent: Provider) => (agent === 'codex' ? trouble : null);
    const result = start(itemsWith('codex', 'claude', 'codex'), tools({ troubleWith }));
    await settle();
    await exits('s0');
    expect(opened()).toEqual(['s0', 's1']);
    await comesUp('s1');
    expect(result.end).toEqual({
      opened: 1,
      failed: [],
      left: 2,
      stop: { kind: 'refused', error: trouble, agent: 'codex' },
    });
  });

  it('opens those with the other first while the program of one is still being installed', async () => {
    vi.useFakeTimers();
    const account = accountIn('running');
    await account.becomes('running', { isSettingUp: 'codex' });
    const result = start(itemsWith('codex', 'claude', 'codex', 'claude'), account.tools);
    await settle();
    expect(opened()).toEqual(['s1', 's3']);
    await comesUp('s1');
    await comesUp('s3');
    expect(opened()).toEqual(['s1', 's3', 's0', 's2']);
    await linkIs('s0', { kind: 'starting' });
    await linkIs('s2', { kind: 'starting' });
    await pass(3 * UP_WITHIN_MS);
    expect(result.end).toBeNull();
    expect(run()).toMatchObject({ total: 4, done: 2 });
    await account.becomes('running');
    await comesUp('s0');
    await comesUp('s2');
    expect(result.end).toEqual({ opened: 4, failed: [], left: 0, stop: null });
  });

  it.each<[Provider, Provider]>([
    ['codex', 'claude'],
    ['claude', 'codex'],
  ])('gives one with %s the time its install takes, and none to %s', async (agent, other) => {
    vi.useFakeTimers();
    const account = accountIn('running');
    const result = start(itemsWith(agent, other), account.tools);
    await settle();
    await account.becomes('running', { isSettingUp: agent });
    for (const [session, whose] of [
      ['s0', agent],
      ['s1', other],
    ] as const) {
      await (whose === 'codex' ? linkIs : programIs)(session, { kind: 'starting' });
    }
    await pass(UP_WITHIN_MS);
    expect(run()?.done).toBe(1);
    await pass(2 * UP_WITHIN_MS);
    expect(result.end).toBeNull();
    await account.becomes('running');
    await pass(UP_WITHIN_MS - 1);
    expect(result.end).toBeNull();
    await pass(1);
    expect(result.end?.failed).toMatchObject([
      { session: 's1', isSlow: true },
      { session: 's0', isSlow: true },
    ]);
  });
});

describe('in a folder whose conversations are all with Codex', () => {
  it('stops at the first that its sign-in keeps back, as with Claude’s', async () => {
    vi.useFakeTimers();
    const result = start(itemsWith('codex', 'codex', 'codex', 'codex'));
    await settle();
    await fails('s0', 'codex_signed_out');
    await fails('s1', 'codex_signed_out');
    expect(opened()).toEqual(['s0', 's1']);
    expect(result.end).toMatchObject({ opened: 0, failed: [], left: 4 });
    expect(result.end?.stop).toEqual({
      kind: 'refused',
      error: expect.objectContaining({ code: 'codex_signed_out' }),
    });
    expect(result.end).not.toHaveProperty('also');
  });
});
