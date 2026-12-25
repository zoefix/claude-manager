// 「開啟全部對話」 and 「關閉全部對話」 in a folder's menu, and 「關閉其他分頁」 in a row's, from the click
// to what the person reads.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { unplugged } from '@/features/accounts/disk/missingDiskTestKit';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { setDraftText, useDraftStore } from '@/features/claudeChat/draft/draftStore';
import { holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { fakeClient, liveHost } from '@/features/terminal/heldTestKit';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { i18n, LANGUAGES } from '@/i18n';
import { apiError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceState, InstanceView, SetupState } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useSidebarStore } from '../sidebarStore';
import { useOpenRuns } from './openRun';
import { UP_WITHIN_MS } from './tabStart';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
const screens = vi.hoisted(() => new Map<string, string>());
vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  readTerminalTail: (tabId: string) => screens.get(tabId) ?? '',
}));
// What starts the tabs opened out of sight: here the tests do.
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

/** The first look at the whole area loads a lot. */
const SLOW = { timeout: 10_000 };
const LEGACY = '/Users/me/Developer/legacy-api';
const ENDPOINTS = '0192f7a0-0006-7000-8001-000000000040';
const PAGING = '0192f7a0-0006-7000-8001-000000000041';
const work = sampleInstance('work');

const connect = () => createMockConnection({ live: false, latency: 0, sampleConversations: true });
/** The question on screen: a toast is an alert dialog too. */
const question = () => screen.queryByRole('alertdialog', { name: /嗎？$/ });
const terminal = () => useTerminalStore.getState();
const order = () => terminal().order[1] ?? [];
/** The tabs open, whichever way the list puts them. */
const open = () => new Set(order());
const sessions = () => order().map((id) => terminal().tabs[id]?.resume ?? null);

function render(connection: MockConnection = connect(), view: InstanceView = work) {
  const rendered = renderWithProviders(<TerminalArea view={view} />, { connection });
  const menuOf = async (name: RegExp) => {
    const tree = await screen.findByRole('treegrid', { name: '對話列表' }, SLOW);
    const row = await within(tree).findByRole('row', { name });
    row.focus();
    await rendered.user.keyboard('{Shift>}{F10}{/Shift}');
    return within(await screen.findByRole('menu'));
  };
  /** What the background service says of the account from now on. */
  const accountIs = (state: InstanceState, setup: SetupState = { kind: 'done' }) =>
    rendered.queryClient.setQueryData<InstanceView[]>(queryKeys.instances, (views) =>
      views?.map((one) =>
        one.instance.id === view.instance.id
          ? { ...one, status: { ...one.status, state, setup } }
          : one,
      ),
    );
  return { ...rendered, menuOf, accountIs };
}

/** The conversation in the tab starts, as its program and its chat would say. */
function comesUp(id: string | undefined, patch: Parameters<typeof showChat>[1] = {}) {
  act(() => {
    terminal().updateTab(id ?? '', { phase: 'ready' });
    showChat(id ?? '', patch);
  });
}

function openHere(session: string, patch: Parameters<typeof showChat>[1] = {}) {
  const id = terminal().openTab(1, 'claude', LEGACY, { chat: true, resume: session });
  terminal().updateTab(id, { phase: 'ready' });
  showChat(id, { sessionId: session, ...patch });
  return id;
}

afterEach(() => {
  vi.useRealTimers();
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useOpenRuns.setState({ runs: {} });
  useChatStore.setState({ chats: {} });
  useDraftStore.setState({ drafts: {} });
  terminal().closeAll();
  resetChatHosts();
  toastQueue.clear();
  screens.clear();
});

describe('opening all of a folder’s conversations', () => {
  it('opens a few without asking, shows how far it got, and says so at the end', async () => {
    const { user, menuOf, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    expect(menu.getByRole('menuitem', { name: /^關閉全部對話/ })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
    expect(menu.getByText('沒有開著分頁的對話')).toBeInTheDocument();
    await user.click(menu.getByRole('menuitem', { name: '開啟全部對話，共 2 段' }));
    await waitFor(() => expect(sessions()).toEqual([ENDPOINTS, PAGING]));
    expect(question()).toBeNull();
    // Nothing was on screen: the first shows, and the other stays behind it.
    expect(terminal().active[1]).toBe(order()[0]);
    const progress = screen.getByRole('progressbar', { name: '正在開啟「legacy-api」的對話' });
    expect(progress).toHaveAttribute('aria-valuetext', '0/2');
    comesUp(order()[0]);
    await waitFor(() => expect(progress).toHaveAttribute('aria-valuetext', '1/2'));
    comesUp(order()[1]);
    expect(await screen.findByText('已開啟 2 段對話')).toBeInTheDocument();
    expect(screen.queryByRole('progressbar')).toBeNull();
    unmount();
  });

  it('asks once about many, and opens none when that is answered no', async () => {
    const { user, menuOf, unmount } = render();
    const openAll = async () =>
      user.click(
        (await menuOf(/^app，Developer，/)).getByRole('menuitem', { name: /^開啟全部對話/ }),
      );
    await openAll();
    const asked = await screen.findByRole('alertdialog', { name: /^要開啟 \d+ 段對話嗎？$/ });
    // Said with the title: the focus goes to a button.
    expect(asked).toHaveAccessibleDescription(
      /^每段對話都會執行一個 Claude Code 程式，佔用一些記憶體。/,
    );
    expect(within(asked).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(asked).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(question()).toBeNull());
    expect(order()).toEqual([]);
    expect(useOpenRuns.getState().runs).toEqual({});

    await openAll();
    const again = await screen.findByRole('alertdialog', { name: /嗎？$/ });
    await user.click(within(again).getByRole('button', { name: /^開啟 \d+ 段$/ }));
    await waitFor(() => expect(order()).toHaveLength(2));
    // As the list tells it from the other one of that name.
    const progress = { name: '正在開啟「app · Developer」的對話' };
    expect(screen.getByRole('progressbar', progress)).toBeInTheDocument();
    // From the same menu, or under the card, it stops with what has started.
    await user.click(screen.getByRole('button', { name: '停下' }));
    expect(await screen.findByText('已停下')).toBeInTheDocument();
    expect(screen.getByText(/^已開啟 2 段，還有 \d+ 段沒有開啟。$/)).toBeInTheDocument();
    expect(order()).toHaveLength(2);
    unmount();
  });

  it('says why instead in an account that can’t start', async () => {
    const { user, menuOf, unmount } = render(connect(), unplugged());
    const menu = await menuOf(/^papers/);
    await user.click(menu.getByRole('menuitem', { name: /^開啟全部對話/ }));
    const dialog = await screen.findByRole('alertdialog', { name: '無法啟動「Research」' }, SLOW);
    expect(dialog).toHaveTextContent('磁碟「T7」未連接');
    await user.click(within(dialog).getByRole('button', { name: '關閉' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(terminal().order[4] ?? []).toEqual([]);
    unmount();
  });

  it('leaves one open elsewhere alone unless it is to be taken over', async () => {
    const connection = connect();
    const { call } = connection.client;
    vi.spyOn(connection.client, 'call').mockImplementation(((method: string, params: never) => {
      const { session } = (params ?? {}) as { session?: string };
      return method === 'conversations.inUse' && session === PAGING
        ? Promise.resolve([{ instance: ids.research, busy: false, desktop: false }])
        : call.call(connection.client, method as never, params);
    }) as typeof call);
    const { user, menuOf, unmount } = render(connection);
    const menu = await menuOf(/^legacy-api，/);
    await user.click(menu.getByRole('menuitem', { name: /^開啟全部對話/ }));
    const asked = await screen.findByRole('alertdialog', { name: '要開啟 1 段對話嗎？' });
    expect(within(asked).getByText('修正分頁參數')).toBeInTheDocument();
    expect(within(asked).getByText('Research')).toBeInTheDocument();
    const takeOver = within(asked).getByRole('checkbox', {
      name: /^另外 1 段正開在別處，在這裡也繼續/,
    });
    expect(takeOver).not.toBeChecked();
    await user.click(takeOver);
    await user.click(within(asked).getByRole('button', { name: '開啟 2 段' }));
    await waitFor(() => expect(sessions()).toEqual([ENDPOINTS, PAGING]));
    expect(terminal().tabs[order()[0] ?? '']?.takesOver).toBeUndefined();
    expect(terminal().tabs[order()[1] ?? '']?.takesOver).toBe(true);
    unmount();
  });

  it.each(LANGUAGES)('asks of those elsewhere in the words for one alone, in %s', (language) => {
    const t = i18n.getFixedT(language);
    const one = t('chat.history.inUse.takeOver');
    expect(t('sidebar.bulk.ask.takeOver', { count: 2 })).toContain(one);
  });

  it('names the ones that did not open, and leads to the first', async () => {
    const { user, menuOf, router, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    await user.click(menu.getByRole('menuitem', { name: /^開啟全部對話/ }));
    await waitFor(() => expect(order()).toHaveLength(2));
    const broken = order()[1] ?? '';
    act(() => terminal().updateTab(broken, { phase: 'failed' }));
    comesUp(order()[0]);
    expect(await screen.findByText('1 段對話沒能開啟')).toBeInTheDocument();
    expect(
      screen.getByText('沒能開啟的：「修正分頁參數」。其餘 1 段已經開啟。'),
    ).toBeInTheDocument();
    // It stays until it is closed: above the message box, not over 「送出」.
    expect(toastQueue.visibleToasts[0]?.content).toMatchObject({ leavesBoxFree: true });
    act(() => router.history.push('/settings'));
    await user.click(screen.getByRole('button', { name: '查看' }));
    expect(terminal().active[1]).toBe(broken);
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/1'));
    unmount();
  });

  it.each([
    ['called off', { kind: 'stopping' }, '「Work」的沙箱停了'],
    [
      'to no avail',
      { kind: 'failed', error: apiError('internal', 'no') },
      '「Work」的沙箱沒能啟動',
    ],
  ] as const)('says what became of a start that was %s', async (_, state, title) => {
    const { user, menuOf, accountIs, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    act(() => void accountIs({ kind: 'stopped' }));
    await user.click(menu.getByRole('menuitem', { name: /^開啟全部對話/ }));
    await waitFor(() => expect(order()).toHaveLength(2));
    act(() => {
      accountIs({ kind: 'starting', phase: 'startingLinux' });
      accountIs(state);
      for (const id of order()) terminal().updateTab(id, { phase: 'exited' });
    });
    expect(await screen.findByText(title)).toBeInTheDocument();
    expect(screen.getByText('一段都沒有開啟，還有 2 段。')).toBeInTheDocument();
    unmount();
  });

  it('says once that its start was called off, though the tabs hear of it first', async () => {
    const { user, menuOf, accountIs, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    act(() => void accountIs({ kind: 'stopped' }));
    await user.click(menu.getByRole('menuitem', { name: /^開啟全部對話/ }));
    await waitFor(() => expect(order()).toHaveLength(2));
    act(() => void accountIs({ kind: 'starting', phase: 'startingLinux' }));
    await act(async () => {
      for (const id of order()) terminal().updateTab(id, { phase: 'exited' });
    });
    act(() => void accountIs({ kind: 'stopping' }));
    expect(await screen.findByText('「Work」的沙箱停了')).toBeInTheDocument();
    expect(screen.getByText('一段都沒有開啟，還有 2 段。')).toBeInTheDocument();
    unmount();
  });

  it('names one that is not up in time, which counts from when the account is set up', async () => {
    const { user, menuOf, accountIs, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    await user.click(menu.getByRole('menuitem', { name: /^開啟全部對話/ }));
    await waitFor(() => expect(order()).toHaveLength(2));
    const [first, slow = ''] = order();
    comesUp(first);
    vi.useFakeTimers();
    act(() => {
      accountIs({ kind: 'running' }, { kind: 'pending' });
      holdChatHost(slow, liveHost({ id: slow }, { terminal: null }), fakeClient().client);
    });
    await act(() => vi.advanceTimersByTimeAsync(2 * UP_WITHIN_MS));
    expect(useOpenRuns.getState().runs[work.instance.id]).toMatchObject({ done: 1 });
    act(() => void accountIs({ kind: 'running' }));
    await act(() => vi.advanceTimersByTimeAsync(UP_WITHIN_MS));
    expect(toastQueue.visibleToasts[0]?.content).toMatchObject({
      title: '1 段對話沒能開啟',
      description: '等了兩分鐘還沒啟動好的：「修正分頁參數」。其餘 1 段已經開啟。',
    });
    unmount();
  });

  it('says why nothing can be opened', async () => {
    openHere(ENDPOINTS);
    openHere(PAGING);
    const { user, menuOf, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    expect(menu.getByRole('menuitem', { name: /^開啟全部對話/ })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
    expect(menu.getByText('都已經開著')).toBeInTheDocument();
    expect(menu.getByRole('menuitem', { name: '關閉全部對話，共 2 段' })).not.toHaveAttribute(
      'aria-disabled',
    );
    await user.keyboard('{Escape}');
    unmount();
  });
});

describe('closing all of a folder’s conversations', () => {
  it('closes them at once when none is busy, says they stay, and leaves the shell', async () => {
    const elsewhere = terminal().openTab(1, 'claude', '/Users/me/Developer/app', { chat: true });
    openHere(ENDPOINTS);
    openHere(PAGING);
    const sh = terminal().openTab(1, 'shell', LEGACY);
    const { user, menuOf, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    await user.click(menu.getByRole('menuitem', { name: '關閉全部對話，共 2 段' }));
    expect(await screen.findByText('已關閉 2 段對話')).toBeInTheDocument();
    expect(screen.getByText('它們還在列表上，隨時能再開啟。')).toBeInTheDocument();
    expect(question()).toBeNull();
    expect(open()).toEqual(new Set([elsewhere, sh]));
    unmount();
  });

  it('asks once about the busy ones, and can leave those open', async () => {
    const busy = openHere(ENDPOINTS, { isRunning: true });
    openHere(PAGING);
    const { user, menuOf, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    await user.click(menu.getByRole('menuitem', { name: /^關閉全部對話/ }));
    const asked = await screen.findByRole('alertdialog', { name: '要關閉 2 段對話嗎？' });
    expect(asked).toHaveAccessibleDescription(
      /^其中 1 段還有事沒做完：\s*舊 API 的 v1 端點下線計畫\s*正在回覆/,
    );
    expect(within(asked).getByText('舊 API 的 v1 端點下線計畫')).toBeInTheDocument();
    expect(within(asked).getByText('正在回覆')).toBeInTheDocument();
    expect(asked).toHaveTextContent('沒寫完的回覆會斷在那裡');
    expect(asked).not.toHaveTextContent('草稿');
    expect(asked).toHaveTextContent('關掉的對話還在列表上，隨時能再開啟。');
    expect(within(asked).getByRole('button', { name: '全部關閉（2）' })).toBeInTheDocument();
    expect(within(asked).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(asked).getByRole('button', { name: '只關閒置的（1）' }));
    await waitFor(() => expect(order()).toEqual([busy]));
    expect(await screen.findByText('已關閉 1 段對話')).toBeInTheDocument();
    unmount();
  });

  it('goes by how they are when it is answered', async () => {
    const first = openHere(ENDPOINTS);
    // Nothing was said in it: it has no place in the list without its tab, nor has its draft.
    const fresh = terminal().openTab(1, 'claude', LEGACY, { chat: true });
    setDraftText(fresh, 'half a sentence');
    const { user, menuOf, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    await user.click(menu.getByRole('menuitem', { name: /^關閉全部對話/ }));
    const asked = await screen.findByRole('alertdialog', { name: /嗎？$/ });
    expect(within(asked).getByText('有沒送出的草稿')).toBeInTheDocument();
    expect(asked).toHaveTextContent('還沒說過話的新對話關掉後不會留在列表上，草稿也不會保留。');
    expect(asked).toHaveTextContent('說過話的對話關掉後還在列表上，隨時能再開啟。');
    // The idle one starts to answer while the question is up.
    act(() => patchChat(first, { isRunning: true }));
    await user.click(within(asked).getByRole('button', { name: '只關閒置的（1）' }));
    await waitFor(() => expect(question()).toBeNull());
    expect(open()).toEqual(new Set([first, fresh]));
    unmount();
  });

  it.each(['全部關閉（2）', '只關閒置的（1）'])(
    'leaves open what opened while it was asked: %s',
    async (answer) => {
      const busy = openHere(ENDPOINTS, { isRunning: true });
      openHere(PAGING);
      const { user, menuOf, unmount } = render();
      const menu = await menuOf(/^legacy-api，/);
      await user.click(menu.getByRole('menuitem', { name: /^關閉全部對話/ }));
      const asked = await screen.findByRole('alertdialog', { name: '要關閉 2 段對話嗎？' });
      let since = '';
      act(() => {
        since = terminal().openTab(1, 'claude', LEGACY, { chat: true });
      });
      comesUp(since);
      await user.click(within(asked).getByRole('button', { name: answer }));
      const staying = answer.startsWith('只關') ? [busy, since] : [since];
      await waitFor(() => expect(open()).toEqual(new Set(staying)));
      unmount();
    },
  );

  it('closes none when that is answered no', async () => {
    const only = openHere(ENDPOINTS, { isRunning: true });
    const { user, menuOf, unmount } = render();
    const menu = await menuOf(/^legacy-api，/);
    await user.click(menu.getByRole('menuitem', { name: '關閉全部對話，共 1 段' }));
    const asked = await screen.findByRole('alertdialog', { name: /嗎？$/ });
    // None is idle: that choice is not there.
    expect(within(asked).queryByRole('button', { name: /^只關閒置的/ })).toBeNull();
    await user.click(within(asked).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(question()).toBeNull());
    expect(order()).toEqual([only]);
    unmount();
  });
});

describe('where the account has both agents', () => {
  const view = { ...work, instance: { ...work.instance, hasCodex: true } };
  /** The folder's menu, and what is behind its row for closing: whose there are to close. */
  const closing = async (rendered: ReturnType<typeof render>) => {
    const menu = await rendered.menuOf(/^legacy-api，/);
    await rendered.user.click(await menu.findByRole('menuitem', { name: /^關閉全部對話/ }));
    return within(await screen.findByRole('menu', { name: /^關閉全部對話/ }));
  };
  const said = (menu: Awaited<ReturnType<typeof closing>>) =>
    menu.getAllByRole('menuitem').map((row) => [row.textContent, row.getAttribute('aria-label')]);

  it('closes those with one of them, and leaves the others open', async () => {
    terminal().updateTab(openHere(ENDPOINTS), { provider: 'codex' });
    const claude = openHere(PAGING);
    const rendered = render(connect(), view);
    const choices = await closing(rendered);
    expect(said(choices)).toEqual([
      ['全部2', '關閉全部對話，共 2 段'],
      ['Claude1', '關閉 Claude 對話，共 1 段'],
      ['Codex1', '關閉 Codex 對話，共 1 段'],
    ]);
    await rendered.user.click(choices.getByRole('menuitem', { name: /^關閉 Codex/ }));
    expect(await screen.findByText('已關閉 1 段對話')).toBeInTheDocument();
    expect(order()).toEqual([claude]);
    expect(screen.queryByRole('menu')).toBeNull();

    // With one agent's left there is nothing to choose from: the row does it at once.
    const menu = await rendered.menuOf(/^legacy-api，/);
    const row = menu.getByRole('menuitem', { name: '關閉全部對話，共 1 段' });
    expect(row).not.toHaveAttribute('aria-haspopup');
    await rendered.user.click(row);
    await waitFor(() => expect(order()).toEqual([]));
    rendered.unmount();
  });

  it('asks only about those that would close', async () => {
    const codex = openHere(ENDPOINTS, { isRunning: true });
    terminal().updateTab(codex, { provider: 'codex' });
    openHere(PAGING, { isRunning: true });
    const rendered = render(connect(), view);
    const choices = await closing(rendered);
    await rendered.user.click(choices.getByRole('menuitem', { name: /^關閉 Claude/ }));
    const asked = await screen.findByRole('alertdialog', { name: '要關閉 1 段 Claude 對話嗎？' });
    expect(within(asked).getAllByRole('listitem')).toHaveLength(1);
    expect(within(asked).getByText('修正分頁參數')).toBeInTheDocument();
    await rendered.user.click(within(asked).getByRole('button', { name: /^全部關閉|^關閉 1/ }));
    await waitFor(() => expect(order()).toEqual([codex]));
    rendered.unmount();
  });

  it('says whose each busy one is, after its title', async () => {
    terminal().updateTab(openHere(ENDPOINTS, { isRunning: true }), { provider: 'codex' });
    openHere(PAGING, { isRunning: true });
    const rendered = render(connect(), view);
    const { user, unmount } = rendered;
    const choices = await closing(rendered);
    await user.click(choices.getByRole('menuitem', { name: /^關閉全部對話/ }));
    const asked = await screen.findByRole('alertdialog', { name: '要關閉 2 段對話嗎？' });
    const rows = within(asked)
      .getAllByRole('listitem')
      .map((row) => row.textContent);
    expect(rows).toHaveLength(2);
    expect(rows.find((row) => row?.includes('Codex'))).toMatch(/^舊 API 的 v1 端點下線計畫Codex/);
    expect(rows.find((row) => !row?.includes('Codex'))).toMatch(/\S+Claude/);
    unmount();
  });
});

describe('closing every tab but one', () => {
  const closeOthers = '關閉其他分頁';

  it('closes the idle ones without a word, and keeps the conversations under it', async () => {
    const kept = openHere(ENDPOINTS);
    const under = terminal().openTab(1, 'claude', LEGACY, { chat: true, parent: kept });
    openHere(PAGING);
    const sh = terminal().openTab(1, 'shell', LEGACY);
    terminal().updateTab(sh, { phase: 'ready' });
    screens.set(sh, 'me@work:~/legacy-api$ ');
    const { user, menuOf, unmount } = render();
    const menu = await menuOf(/^舊 API 的 v1 端點下線計畫/);
    await user.click(menu.getByRole('menuitem', { name: closeOthers }));
    await waitFor(() => expect(open()).toEqual(new Set([kept, under])));
    expect(question()).toBeNull();
    unmount();
  });

  it('ends the opening of a folder’s conversations that is under way', async () => {
    const { user, menuOf, unmount } = render();
    const folder = await menuOf(/^legacy-api，/);
    await user.click(folder.getByRole('menuitem', { name: /^開啟全部對話/ }));
    const progress = '正在開啟「legacy-api」的對話';
    expect(await screen.findByText(progress)).toBeInTheDocument();
    await waitFor(() => expect(order()).toHaveLength(2));
    const row = await menuOf(/^舊 API 的 v1 端點下線計畫/);
    await user.click(row.getByRole('menuitem', { name: closeOthers }));
    await waitFor(() => expect(sessions()).toEqual([ENDPOINTS]));
    expect(screen.queryByText(progress)).toBeNull();
    unmount();
  });

  it('asks once about those that are busy, a shell that runs something among them', async () => {
    const kept = openHere(ENDPOINTS);
    const answering = openHere(PAGING, { isRunning: true });
    const idle = terminal().openTab(1, 'claude', LEGACY, { chat: true });
    const sh = terminal().openTab(1, 'shell', LEGACY);
    terminal().updateTab(sh, { phase: 'ready' });
    screens.set(sh, 'ready in 312 ms');
    const { user, menuOf, unmount } = render();
    const choose = async () =>
      user.click(
        (await menuOf(/^舊 API 的 v1 端點下線計畫/)).getByRole('menuitem', { name: closeOthers }),
      );
    await choose();
    const asked = await screen.findByRole('alertdialog', { name: '要關閉另外 3 個分頁嗎？' });
    expect(asked).toHaveTextContent('其中 2 個還有事沒做完：');
    expect(within(asked).getByText('可能有程式在跑')).toBeInTheDocument();
    expect(asked).toHaveTextContent('Shell 裡在跑的程式會停掉。');
    await user.click(within(asked).getByRole('button', { name: '只關閒置的（1）' }));
    await waitFor(() => expect(open()).toEqual(new Set([kept, answering, sh])));
    expect(terminal().tabs[idle]).toBeUndefined();

    await waitFor(() => expect(question()).toBeNull());
    await choose();
    const again = await screen.findByRole('alertdialog', { name: /嗎？$/ });
    await user.click(within(again).getByRole('button', { name: '全部關閉（2）' }));
    await waitFor(() => expect(order()).toEqual([kept]));
    unmount();
  });
});
