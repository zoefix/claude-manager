// 「在桌面版繼續」 in a conversation's menu: which ones have it, and where it leads.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
import { dismissMove } from '@/features/continueInDesktop/moveFlow';
import { showMove, useMoves } from '@/features/continueInDesktop/moves';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import { provideDesktopApp } from '@/ipc/desktopApp';
import { apiError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { InstanceView } from '@/ipc/types';
import { codexAlone, ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { setProjectOpen, useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const APP = '/Users/me/Developer/app';
const SPEED = '0192f7a0-0006-7000-8001-000000000005';
/** With its reason under it when it is greyed out. */
const ACTION = /^在桌面版繼續/;
const work = sampleInstance('work');

const connect = (pluginChat: 'off' | 'idle' = 'off') =>
  createMockConnection({ live: false, latency: 0, sampleConversations: true, pluginChat });

async function openMenu(name: RegExp, connection: MockConnection, view: InstanceView = work) {
  const rendered = renderWithProviders(<TerminalArea view={view} />, { connection });
  const tree = await screen.findByRole('treegrid', { name: '對話列表' });
  const row = await within(tree).findByRole('row', { name });
  row.focus();
  await rendered.user.keyboard('{Shift>}{F10}{/Shift}');
  const menu = await screen.findByRole('menu');
  return { ...rendered, menu, action: within(menu).queryByRole('menuitem', { name: ACTION }) };
}

afterEach(() => {
  for (const key of Object.keys(useMoves.getState().moves)) dismissMove(key);
  useSidebarStore.setState({ showHeadless: {}, projects: {}, folded: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
  toastQueue.clear();
});

describe('going on in Claude Desktop from the list', () => {
  it('opens Claude Desktop and hands it the conversation, without a tab here', async () => {
    const connection = connect();
    const call = vi.spyOn(connection.client, 'call');
    const { user, action, unmount } = await openMenu(/^首頁載入速度/, connection);
    expect(connection.desktopApp.isUp(ids.work)).toBe(false);
    await user.click(action as HTMLElement);
    expect(await screen.findByText('正在桌面版繼續')).toBeInTheDocument();
    expect(connection.desktopApp.isUp(ids.work)).toBe(true);
    const asked = call.mock.calls.filter(
      ([method]) => method === 'conversations.continueInDesktop',
    );
    // Asked first, which found it closed; then handed over.
    expect(asked.map(([, params]) => params)).toEqual([
      { instance: ids.work, session: SPEED, stop: false },
      { instance: ids.work, session: SPEED, stop: false },
    ]);
    expect(useTerminalStore.getState().order[1] ?? []).toEqual([]);
    unmount();
  });

  it('is said in its ended tab on screen, though no host of it says so', async () => {
    const connection = connect();
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    store.updateTab(id, { phase: 'exited', exitCode: 0 });
    const { user, action, unmount } = await openMenu(/^首頁載入速度/, connection);
    await user.click(action as HTMLElement);
    await waitFor(() =>
      expect(useTerminalStore.getState().tabs[id]?.held).toEqual({
        kind: 'ended',
        reason: 'claude_desktop',
      }),
    );
    expect(toastQueue.visibleToasts).toEqual([]);
    unmount();
  });

  it('is not there for what is left of one once the account has no Claude', async () => {
    const { menu, action, unmount } = await openMenu(/^首頁載入速度/, connect(), codexAlone(work));
    expect(within(menu).getAllByRole('menuitem').length).toBeGreaterThan(0);
    expect(action).toBeNull();
    unmount();
  });

  it('asks what becomes of a turn that goes on in its tab', async () => {
    const connection = connect();
    await connection.desktopApp.open(ids.work);
    const { client } = connection;
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    store.updateTab(id, { phase: 'ready' });
    showChat(id, { sessionId: SPEED, isRunning: true });
    const real = client.call.bind(client);
    const refusal = { code: 'conversation_in_use', message: 'open', params: { place: 'linux' } };
    const call = vi.spyOn(client, 'call').mockImplementation(((method: string, params: never) => {
      const isMove = method === 'conversations.continueInDesktop';
      if (isMove && !(params as { stop?: boolean }).stop) return Promise.reject(refusal);
      return real(method as never, params);
    }) as typeof client.call);
    const { user, action, unmount } = await openMenu(/^首頁載入速度/, connection);
    await user.click(action as HTMLElement);
    const dialog = await screen.findByRole('alertdialog', { name: 'Claude 正在回覆這段對話' });
    await user.click(within(dialog).getByRole('button', { name: '現在停下，馬上過去' }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('conversations.continueInDesktop', {
        instance: ids.work,
        session: SPEED,
        stop: true,
      }),
    );
    expect(await screen.findByText('正在桌面版繼續')).toBeInTheDocument();
    unmount();
  });
});

describe('the row of a conversation Claude Desktop has', () => {
  /** Its ended tab, behind another one, and the row pressed. */
  async function pressRow(tab: Partial<TerminalTab>) {
    const connection = connect();
    const call = vi.spyOn(connection.client, 'call');
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    store.updateTab(id, { phase: 'exited', exitCode: 0, ...tab });
    const other = store.openTab(1, 'shell', APP);
    const rendered = renderWithProviders(<TerminalArea view={work} />, { connection });
    const tree = await screen.findByRole('treegrid', { name: '對話列表' });
    expect(useTerminalStore.getState().active[1]).toBe(other);
    await rendered.user.click(await within(tree).findByText('首頁載入速度'));
    expect(useTerminalStore.getState().active[1]).toBe(id);
    expect(useTerminalStore.getState().order[1]).toHaveLength(2);
    expect(useTerminalStore.getState().tabs[id]?.phase).toBe('exited');
    expect(call.mock.calls.some(([method]) => method === 'conversations.inUse')).toBe(false);
    rendered.unmount();
  }

  it('shows the tab that leads back there, and takes nothing up', async () => {
    await pressRow({ held: { kind: 'ended', reason: 'claude_desktop' } });
  });

  it('takes nothing up either while it is being handed over', async () => {
    showMove(
      { instance: ids.work, slot: 1, session: SPEED, title: '首頁載入速度' },
      { kind: 'handing' },
    );
    await pressRow({});
  });
});

describe('taking up from the menu one that went to Claude Desktop', () => {
  it('asks first while nobody can say whether it is still open there', async () => {
    const connection = connect();
    const real = connection.client.call.bind(connection.client);
    vi.spyOn(connection.client, 'call').mockImplementation(((method, params) =>
      method === 'conversations.inUse'
        ? Promise.reject(apiError('guest_unreachable', 'no answer'))
        : real(method, params)) as DaemonClient['call']);
    const store = useTerminalStore.getState();
    const id = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    const held = { kind: 'ended', reason: 'claude_desktop' } as const;
    store.updateTab(id, { phase: 'exited', exitCode: 0, held });
    const { user, menu, unmount } = await openMenu(/^首頁載入速度/, connection);
    await user.click(within(menu).getByRole('menuitem', { name: '接續對話' }));
    const unsure = { name: '還不能確定這段對話有沒有開在別處' };
    const dialog = await screen.findByRole('alertdialog', unsure);
    expect(useTerminalStore.getState().tabs[id]?.phase).toBe('exited');
    await user.click(within(dialog).getByRole('button', { name: '在這裡也繼續' }));
    await waitFor(() => expect(useTerminalStore.getState().tabs[id]).toBeUndefined());
    const { tabs, active } = useTerminalStore.getState();
    expect(tabs[active[1] ?? '']).toMatchObject({ resume: SPEED, takesOver: true });
    unmount();
  });
});

describe('a conversation that can’t go on in Claude Desktop', () => {
  it('has no such action where this computer can’t show Claude Desktop', async () => {
    const connection = connect();
    provideDesktopApp(connection.host, {
      isSupported: false,
      open: async () => {},
      statuses: async () => [],
      onStatus: () => () => {},
    });
    const { action, unmount } = await openMenu(/^首頁載入速度/, connection);
    expect(action).toBeNull();
    unmount();
  });

  it.each([
    ['ran in the background, for another account or a script', /^每晚的相依套件檢查/],
    ['is kept only in Linux', /^在沙箱裡試 Rust 的 async/],
  ])('has none when it %s', async (_why, name) => {
    useSidebarStore.setState({ showHeadless: { [ids.work]: true } });
    setProjectOpen(ids.work, '/home/claude/scratch', true);
    const { menu, action, unmount } = await openMenu(name, connect());
    expect(within(menu).getAllByRole('menuitem').length).toBeGreaterThan(0);
    expect(action).toBeNull();
    unmount();
  });

  it('says to wait while the account is being stopped', async () => {
    const view: InstanceView = {
      ...work,
      status: { ...work.status, state: { kind: 'stopping' } },
    };
    const { action, unmount } = await openMenu(/^首頁載入速度/, connect(), view);
    expect(action).toHaveAttribute('aria-disabled', 'true');
    expect(action).toHaveTextContent('帳號正在停止或刪除，現在不能開桌面版');
    unmount();
  });

  it('says to wait for the plugin that opened it, until that ends it', async () => {
    const { action, unmount } = await openMenu(
      /^列出還沒做完的 TODO，執行中，插件/,
      connect('idle'),
    );
    expect(action).toHaveAttribute('aria-disabled', 'true');
    expect(action).toHaveTextContent('等插件結束它以後才能過去');
    unmount();
  });
});
