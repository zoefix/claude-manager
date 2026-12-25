// Conversations that run nowhere, opened from the list. With the account stopped, one with Codex
// only comes on screen to be read, and starts once the person goes on with it, where one with
// Claude starts its account, as ever. And a copy of one at work, which takes the turn that runs
// along, is made once the person agreed to that.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
import { createDaemonChat } from '@/features/claudeChat/viewer/daemonState';
import { feedViewer, putDaemonChat } from '@/features/claudeChat/viewer/daemonStore';
import { chatRef, DaemonLog } from '@/features/claudeChat/viewer/fixtures/daemonLog';
import { endView, INITIAL_VIEW } from '@/features/claudeChat/viewer/viewState';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { APP } from '@/ipc/mock/chats/tabTestKit';
import { personalConversation } from '@/ipc/mock/conversationIndex';
import type { ConversationIndex } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

const SLOT = 2;
const WITH_CODEX = '登入逾時的錯誤訊息';
const CODEX = personalConversation(10);
const WITH_CLAUDE = '整理這週的會議記錄';
const CLAUDE = personalConversation(1);

const store = () => useTerminalStore.getState();
const tabs = () => (store().order[SLOT] ?? []).flatMap((id) => store().tabs[id] ?? []);
const onScreen = () => store().tabs[store().active[SLOT] ?? ''];

/** Personal's list, the account having both, and running or not. */
async function show(
  kind: 'running' | 'stopped',
  connection = createMockConnection({ live: false, latency: 0, sampleConversations: true }),
) {
  connection.scenarios.codex.play(SLOT, 'signedIn');
  const { instance, status } = sampleInstance('personal');
  const view = {
    instance: { ...instance, hasCodex: true },
    status: { ...status, state: { kind } },
  };
  const { user, unmount } = renderWithProviders(<TerminalArea view={view} />, { connection });
  const tree = within(await screen.findByRole('treegrid', { name: '對話列表' }));
  const row = async (title: string) =>
    (await tree.findByText(title)).closest('[role="row"]') as HTMLElement;
  return {
    user,
    unmount,
    row,
    click: async (title: string) => user.click(await tree.findByText(title)),
    /** Chooses `item` in the menu of the row with `title`. */
    choose: async (title: string, item: string) => {
      (await row(title)).focus();
      await user.keyboard('{Shift>}{F10}{/Shift}');
      const menu = within(await screen.findByRole('menu'));
      await user.click(menu.getByRole('menuitem', { name: item }));
    },
  };
}

/** A tab opened to read the conversation with Codex, which `why` keeps from going on. */
function openPast(why?: 'archived' | 'missing'): string {
  const options = { chat: true, provider: 'codex', resume: CODEX, isPast: true } as const;
  const chat = chatRef(CODEX);
  const log = new DaemonLog(chat);
  log.status = {
    state: 'finished',
    isLive: false,
    turnTokens: 0,
    cannotSend: 'notRunning',
    ...(why ? { cannotResume: why } : {}),
  };
  const view = endView({ ...INITIAL_VIEW, pane: 'chat' }, 'bridge_ended');
  let id = '';
  act(() => {
    id = store().openTab(SLOT, 'claude', APP, options);
    putDaemonChat(id, createDaemonChat(chat, view));
    feedViewer(id, { kind: 'opened', opened: log.opened() });
  });
  return id;
}

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  store().closeAll();
  useChatStore.setState({ chats: {}, viewers: {} });
  toastQueue.clear();
  vi.restoreAllMocks();
});

describe('one with Codex, while its account is stopped', () => {
  it('comes on screen to be read, however often it is chosen, and does not count as over', async () => {
    const { click, row, unmount } = await show('stopped');
    await click(WITH_CODEX);
    await waitFor(() => expect(tabs()).toHaveLength(1));
    const opened = tabs()[0]?.id;
    const past = { provider: 'codex', resume: CODEX, isPast: true, phase: 'exited' };
    expect(onScreen()).toMatchObject({ id: opened, chat: true, cwd: APP, ...past });

    act(() => void store().openTab(SLOT, 'shell', APP));
    await click(WITH_CODEX);
    expect(onScreen()?.id).toBe(opened);
    await click(WITH_CODEX);
    expect(tabs()).toHaveLength(2);
    expect(onScreen()).toMatchObject({ id: opened, ...past });

    const shown = await row(WITH_CODEX);
    expect(shown).toHaveAttribute('data-current', 'true');
    expect(shown.getAttribute('aria-label')?.split('，')).toContain('未執行');
    expect(shown.querySelector('.ended')).toBeNull();
    unmount();
  });

  it('goes on in place of what was read once the person asks for that', async () => {
    const { click, choose, unmount } = await show('stopped');
    await click(WITH_CODEX);
    await waitFor(() => expect(tabs()).toHaveLength(1));
    const read = tabs()[0]?.id ?? '';
    await choose(WITH_CODEX, '接續對話');
    await waitFor(() => expect(store().tabs[read]).toBeUndefined());
    expect(tabs()).toHaveLength(1);
    expect(onScreen()).toMatchObject({ provider: 'codex', resume: CODEX, phase: 'connecting' });
    expect(onScreen()?.isPast).toBeUndefined();
    unmount();
  });

  it('names the command that goes on with it where its folder is only in the sandbox', async () => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const real = connection.client.call.bind(connection.client);
    vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
      const answer = await real(method, params as never);
      if (method !== 'conversations.index') return answer as never;
      const index = answer as ConversationIndex;
      const projects = index.projects.map((project) => ({ ...project, isLinuxOnly: true }));
      return { ...index, projects } as never;
    });
    const copied = vi.spyOn(connection.host, 'copyText');
    const { user, click, unmount } = await show('stopped', connection);
    await click(WITH_CODEX);
    const said = await screen.findByRole('alertdialog', { name: '這段對話只在帳號的沙箱裡' });
    expect(said).toHaveTextContent(
      '它的資料夾沒有從這台電腦共用，只能在沙箱的終端機用 codex resume 接續。',
    );
    await user.click(within(said).getByRole('button', { name: '複製指令' }));
    expect(copied).toHaveBeenCalledExactlyOnceWith(`cd '${APP}' && codex resume ${CODEX}`);
    expect(tabs()).toEqual([]);
    unmount();
  });
});

describe('one that would start right away', () => {
  it.each([
    ['with Claude, its account stopped', 'stopped', WITH_CLAUDE, CLAUDE],
    ['with Claude, its account running', 'running', WITH_CLAUDE, CLAUDE],
    ['with Codex, its account running', 'running', WITH_CODEX, CODEX],
  ] as const)('does: %s', async (_which, state, title, session) => {
    const { click, unmount } = await show(state);
    await click(title);
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(onScreen()).toMatchObject({ resume: session, phase: 'connecting' });
    expect(onScreen()?.isPast).toBeUndefined();
    unmount();
  });

  it('does also from the tab it was only read in, but not one Codex put away or lost', async () => {
    const { click, unmount } = await show('running');
    for (const why of ['archived', 'missing'] as const) {
      const id = openPast(why);
      act(() => void store().openTab(SLOT, 'shell', APP));
      await click(WITH_CODEX);
      await click(WITH_CODEX);
      expect(onScreen()).toMatchObject({ id, isPast: true, phase: 'exited' });
      act(() => store().closeAll());
    }
    const id = openPast();
    await click(WITH_CODEX);
    await waitFor(() => expect(store().tabs[id]).toBeUndefined());
    expect(onScreen()).toMatchObject({ provider: 'codex', resume: CODEX, phase: 'connecting' });
    unmount();
  });
});

describe('a copy of one that is open', () => {
  const openRunning = (session: string, isRunning: boolean) => {
    const provider = session === CODEX ? ({ provider: 'codex' } as const) : {};
    const options = { chat: true, resume: session, ...provider };
    const id = store().openTab(SLOT, 'claude', APP, options);
    store().updateTab(id, { phase: 'ready' });
    showChat(id, { sessionId: session, isRunning });
    return id;
  };
  const TAKES_ALONG = '把正在進行的這一輪也帶過去？';
  const question = () => screen.queryByRole('alertdialog', { name: TAKES_ALONG });

  it('waits for the person where the turn that runs would go along', async () => {
    const original = openRunning(CODEX, true);
    const { user, choose, unmount } = await show('running');
    await choose(WITH_CODEX, '複製成新對話');
    await waitFor(() => expect(question()).not.toBeNull());
    await user.click(screen.getByRole('button', { name: '取消' }));
    await waitFor(() => expect(question()).toBeNull());
    expect(tabs().map(({ id }) => id)).toEqual([original]);

    await choose(WITH_CODEX, '複製成新對話');
    await user.click(await screen.findByRole('button', { name: '分出新對話' }));
    await waitFor(() => expect(tabs()).toHaveLength(2));
    expect(onScreen()).toMatchObject({ provider: 'codex', resume: CODEX, fork: true });
    unmount();
  });

  it.each([
    ['Codex is done with its turn', WITH_CODEX, CODEX, false],
    ['it is with Claude, as ever', WITH_CLAUDE, CLAUDE, true],
  ] as const)('is made at once where %s', async (_why, title, session, isRunning) => {
    openRunning(session, isRunning);
    const { choose, unmount } = await show('running');
    await choose(title, '複製成新對話');
    await waitFor(() => expect(tabs()).toHaveLength(2));
    expect(question()).toBeNull();
    expect(onScreen()).toMatchObject({ resume: session, fork: true });
    unmount();
  });
});
