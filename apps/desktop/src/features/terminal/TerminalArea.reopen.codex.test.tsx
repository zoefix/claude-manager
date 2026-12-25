// A conversation with Codex from its first words on, on the account's own page: its tab is closed,
// the list has it, ⇧⌘T and its row each take it up again, a new tab lists it to be looked at, and
// with the account stopped the first two only show what this computer kept of it. Every part is
// the app's own; the daemon is the mock.
import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { sendDraft } from '@/features/claudeChat/composerSend';
import { setDraftText } from '@/features/claudeChat/draft/draftStore';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { requestCloseTab } from '@/features/claudeChat/worktree/worktreeClose';
import { useSidebarStore } from '@/features/sidebar/sidebarStore';
import { createMockConnection } from '@/ipc/mock';
import { APP } from '@/ipc/mock/chats/tabTestKit';
import { useInstanceById } from '@/ipc/queries';
import type { ChatRef } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { resetChatHosts } from './chatHosts';
import { forgetAllClosed } from './closedConversations';
import { chat, tabOf, terminal, userTexts } from './heldChatPlay';
import { resetHostRecords } from './hostRecord';
import { resetHostRestore } from './hostRestore';
import { TerminalArea } from './TerminalArea';
import { openTerminalTab } from './tabActions';
import { disposeTerminal } from './terminalRegistry';
import { useHeldTabs } from './useHeldTabs';

// As in the app: a tab with either opens with its conversation, not a terminal.
vi.mock('@/features/claudeChat/featureFlag', () => ({ CHAT_BY_DEFAULT: true }));
vi.mock('./BackgroundSessions', () => ({ BackgroundSessions: () => null }));
vi.mock('@xterm/xterm', async () => ({ Terminal: (await import('./heldTestKit')).FakeTerminal }));
vi.mock('@xterm/addon-fit', async () => ({ FitAddon: (await import('./heldTestKit')).FakeFit }));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));

const SLOT = 2;
const WORDS = '登入頁的按鈕太小';
const MORE = '改好了告訴我';
const LIST = '對話列表';
const ROW = new RegExp(`^${WORDS}，`);
const KEPT = /^看到的是留在這台電腦上的內容，到 .+ 為止$/;
const TIMEOUT = 60_000;

let leave = () => {};

/** The account's page, in a window that keeps up with the hosts of its tabs. */
function Page() {
  useHeldTabs();
  const view = useInstanceById(ids.personal);
  return view && <TerminalArea view={view} />;
}

const pass = (milliseconds: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds);
    await vi.dynamicImportSettled();
  });

/** How the tab on screen stands, to say when what it was to do did not come. */
function standing(): string {
  const id = terminal().active[SLOT];
  if (!id) return 'no tab';
  const { phase, error, chat: isChat, held } = tabOf(id);
  const shown = useChatStore.getState().chats[id];
  const said = shown?.items.map(({ kind }) => kind);
  const conversation = shown && { phase: shown.phase, isRunning: shown.isRunning, said };
  return JSON.stringify({ tab: { phase, error, isChat, held }, conversation });
}

/** Lets time pass, a little at a time, until `check` holds. */
async function until(what: string, check: () => boolean): Promise<void> {
  for (let waited = 0; !check(); waited += 250) {
    if (waited >= TIMEOUT) throw new Error(`${what} never came to pass: ${standing()}`);
    await pass(250);
  }
}

const onScreen = () => tabOf(terminal().active[SLOT] ?? '');

/** The tab on screen runs its conversation. */
const isUp = () =>
  until('the start', () => {
    const id = terminal().active[SLOT];
    if (!id || tabOf(id).phase !== 'ready') return false;
    return useChatStore.getState().chats[id]?.phase === 'active';
  });

/** The person writes `words` in the box on screen, sends them, and hears Codex out. */
async function say(words: string): Promise<void> {
  const { id } = onScreen();
  act(() => {
    setDraftText(id, words);
    void sendDraft(id);
  });
  await until('the answer', () => {
    const { items, isRunning } = chat(id);
    const at = items.findIndex((item) => item.kind === 'user' && item.text === words);
    return at >= 0 && !isRunning && items.slice(at).some(({ kind }) => kind === 'assistant');
  });
}

/** The list reads again what a closed tab wrote. */
async function close(): Promise<void> {
  act(() => requestCloseTab(onScreen().id));
  expect(terminal().order[SLOT] ?? []).toEqual([]);
  await pass(1000);
}

async function press(chord: string): Promise<void> {
  const key = { cancelable: true, bubbles: true, ...pressChord(chord) };
  act(() => void window.dispatchEvent(new KeyboardEvent('keydown', key)));
  await pass(50);
}

/** Personal, which has both, once something was said to Codex in a tab that is closed since. */
async function show() {
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  connection.scenarios.codex.play(SLOT, 'signedIn');
  const call = vi.spyOn(connection.client, 'call');
  const { user, unmount } = renderWithProviders(<Page />, { connection });
  leave = unmount;
  await screen.findByRole('treegrid', { name: LIST });
  act(() => void openTerminalTab(SLOT, 'claude', APP, { provider: 'codex' }));
  await isUp();
  await say(WORDS);
  const session = chat(onScreen().id).sessionId ?? '';
  await close();

  const asked = (method: string) =>
    call.mock.calls.flatMap(([name, params]) => (name === method ? [params] : []));
  const stateOf = async () => {
    const { status } = await connection.client.call('instance.get', { instance: ids.personal });
    return status.state.kind;
  };
  return {
    user,
    session,
    asked,
    stateOf,
    row: () => within(screen.getByRole('treegrid', { name: LIST })).getByRole('row', { name: ROW }),
    /** What its first tab was told to call it, until Codex gave it a name of its own. */
    standIn: async () => {
      const at = call.mock.calls.findIndex(([method]) => method === 'chat.start');
      const started: { chat: ChatRef } | undefined = await call.mock.results[at]?.value;
      if (!started) throw new Error('nothing was started');
      return started.chat.session;
    },
    stop: async () => {
      const stopping = connection.chatHosts.stopAccounts([ids.personal]);
      await pass(2000);
      await stopping;
    },
  };
}

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  pretendPlatform('mac');
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600);
});

afterEach(() => {
  leave();
  for (const id of Object.keys(terminal().tabs)) disposeTerminal(id);
  terminal().closeAll();
  forgetAllClosed();
  resetHostRestore();
  resetHostRecords();
  resetChatHosts();
  useChatStore.setState({ chats: {}, viewers: {} });
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  forgetFolderPrefs();
  toastQueue.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('a conversation with Codex whose tab was closed', () => {
  it(
    'is in the list as Codex’s, and goes on by ⇧⌘T and by its row, with nothing asked',
    async () => {
      const { user, session, asked, row, standIn } = await show();
      expect(session).not.toBe(await standIn());
      expect(row()).toHaveAttribute('data-key', session);
      const said = row().getAttribute('aria-label')?.split('，') ?? [];
      expect(said.slice(0, 2)).toEqual([WORDS, 'Codex']);
      expect(said).toContain('未執行');
      expect(within(row()).getByTitle('Codex')).toBeVisible();

      const goesOn = async (words: readonly string[]) => {
        await isUp();
        expect(onScreen()).toMatchObject({ provider: 'codex', resume: session });
        const resume = { session, isFork: false };
        expect(asked('chat.start').at(-1)).toMatchObject({ provider: 'codex', resume });
        await until('its past', () => userTexts(onScreen().id).length === words.length);
        expect(userTexts(onScreen().id)).toEqual(words);
        expect(chat(onScreen().id).sessionId).toBe(session);
      };
      await press('⇧⌘T');
      await goesOn([WORDS]);
      await say(MORE);
      await close();
      await user.click(row());
      await goesOn([WORDS, MORE]);
      expect(asked('chat.start')).toHaveLength(3);
      expect(asked('conversations.inUse')).toEqual([]);
      expect(screen.queryByRole('alertdialog')).toBeNull();
    },
    TIMEOUT,
  );

  it(
    'is among the recent ones of a new tab, where it is read before it goes on in its place',
    async () => {
      const { user, session, asked } = await show();
      act(() => void openTerminalTab(SLOT, 'claude', APP, { provider: 'codex' }));
      await isUp();
      const view = () => within(screen.getByRole('region', { name: 'Codex 對話' }));
      await user.click(await view().findByRole('button', { name: new RegExp(`^${WORDS}`) }));
      await until('its words', () => view().queryByRole('log') !== null);
      expect(within(view().getByRole('log')).getByText(WORDS)).toBeVisible();
      expect(asked('chat.start')).toHaveLength(2);
      expect(terminal().order[SLOT]).toEqual([onScreen().id]);

      await user.click(view().getByRole('button', { name: '繼續這段對話' }));
      await until('its own tab', () => onScreen().resume === session);
      await isUp();
      const resume = { session, isFork: false };
      expect(asked('chat.start')).toHaveLength(3);
      expect(asked('chat.start').at(-1)).toMatchObject({ provider: 'codex', resume });
      await until('its past', () => userTexts(onScreen().id).length === 1);
      expect(userTexts(onScreen().id)).toEqual([WORDS]);
      expect(terminal().order[SLOT]).toEqual([onScreen().id]);
      expect(asked('conversations.inUse')).toEqual([]);
    },
    TIMEOUT,
  );

  it(
    'shows what this computer kept of it while the account is stopped, and starts it when asked',
    async () => {
      const { user, session, asked, stateOf, row, stop } = await show();
      await stop();
      const isKept = async () => {
        const bar = await screen.findByRole('region', { name: '這段對話沒有在進行' });
        expect(await within(bar).findByText(KEPT)).toBeVisible();
        const view = within(screen.getByRole('region', { name: 'Codex 對話' }));
        expect((await view.findAllByText(WORDS))[0]).toBeVisible();
        const tab = { provider: 'codex', resume: session, isPast: true, phase: 'exited' };
        expect(onScreen()).toMatchObject(tab);
      };
      await user.click(row());
      await isKept();
      await close();
      await press('⇧⌘T');
      await isKept();
      await pass(10_000);
      expect(await stateOf()).toBe('stopped');
      expect(asked('chat.start')).toHaveLength(1);

      await user.click(screen.getByRole('button', { name: '繼續' }));
      await isUp();
      expect(await stateOf()).toBe('running');
      const resume = { session, isFork: false };
      expect(asked('chat.start').at(-1)).toMatchObject({ provider: 'codex', resume });
      await until('its past', () => userTexts(onScreen().id).length === 1);
      expect(userTexts(onScreen().id)).toEqual([WORDS]);
      expect(asked('instance.start')).toEqual([]);
      expect(asked('conversations.inUse')).toEqual([]);
    },
    TIMEOUT,
  );
});
