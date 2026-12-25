// Conversations with Codex in an account's list: whose each is where it has Claude's too, waiting on
// the person when the account is not signed in to Codex, with the same in its menu but for going on
// in 桌面版, and, as that is Claude's, opened with nothing asked about using both at once. A folder
// starts one with either, and opens or closes those with one of them alone.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { resetStartChoice } from '@/features/accounts/startChoice/startChoiceTestKit';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { providerToStart, rememberProvider } from '@/features/claudeChat/prefs/startProvider';
import { keepLink, useSubSessionStore } from '@/features/claudeChat/subSession/subSessionStore';
import { holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { fakeClient, liveHost } from '@/features/terminal/heldTestKit';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { personalConversation } from '@/ipc/mock/conversationIndex';
import { queryKeys } from '@/ipc/queryKeys';
import type { ConversationIndex, InstanceView } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useOpenRuns } from './projectBulk/openRun';
import { UP_WITHIN_MS } from './projectBulk/tabStart';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

const BOTH = /桌面版/;
const NEW = '在這裡開始新對話';
const NEW_CLAUDE = '在這裡新增 Claude 對話';
const NEW_CODEX = '在這裡新增 Codex 對話';
const DOTFILES = '/Users/me/Developer/dotfiles';
const tabs = () => Object.values(useTerminalStore.getState().tabs);

/** Personal's list beside its open 桌面版, the account having `has`. */
async function show(
  has: Pick<InstanceView['instance'], 'hasClaude' | 'hasCodex'>,
  connection = createMockConnection({ live: false, latency: 0, sampleConversations: true }),
) {
  connection.scenarios.codex.play(2, 'signedIn');
  await connection.desktopApp.open(ids.personal);
  const sample = sampleInstance('personal');
  const view = { ...sample, instance: { ...sample.instance, ...has } };
  const rendered = renderWithProviders(<TerminalArea view={view} />, { connection });
  const tree = within(await screen.findByRole('treegrid', { name: '對話列表' }));
  const menuOf = async (row: HTMLElement) => {
    row.focus();
    await rendered.user.keyboard('{Shift>}{F10}{/Shift}');
    return within(await screen.findByRole('menu'));
  };
  return { ...rendered, tree, menuOf };
}

const question = () => screen.queryByRole('alertdialog', { name: BOTH });
const WITH_CODEX = '登入逾時的錯誤訊息';
const WITH_CLAUDE = '整理這週的會議記錄';
/** What a row says of itself, whole. */
const rowOf = async (tree: Awaited<ReturnType<typeof show>>['tree'], title: string) =>
  (await tree.findByText(title)).closest('[role="row"]') as HTMLElement;
const said = (row: HTMLElement) => row.getAttribute('aria-label')?.split('，') ?? [];

afterEach(() => {
  vi.useRealTimers();
  resetChatHosts();
  useSidebarStore.setState({
    showHeadless: {},
    projects: {},
    folded: {},
    seen: {},
    more: {},
    query: {},
  });
  useOpenRuns.setState({ runs: {} });
  useChatStore.setState({ chats: {} });
  forgetFolderPrefs();
  resetStartChoice();
  toastQueue.clear();
});

describe('whose agent a conversation is with', () => {
  it.each([
    [WITH_CODEX, 'Codex'],
    [WITH_CLAUDE, 'Claude'],
  ])('stands before every title where the account has both: %s', async (title, name) => {
    const { tree, unmount } = await show({ hasCodex: true });
    const row = await rowOf(tree, title);
    expect(said(row).slice(0, 2)).toEqual([title, name]);
    const mark = within(row).getByTitle(name);
    expect(mark).toBeVisible();
    expect(mark.nextElementSibling).toHaveTextContent(title);
    unmount();
  });

  it('stands on no shell, which is nobody’s', async () => {
    const { tree, unmount } = await show({ hasCodex: true });
    act(() => void openTerminalTab(2, 'shell', '/Users/me/Developer/app'));
    const row = await tree.findByRole('row', { name: /Shell/ });
    expect(within(row).queryByTitle(/^(Claude|Codex)$/)).toBeNull();
    expect(row.getAttribute('aria-label')).not.toMatch(/Claude|Codex/);
    unmount();
  });

  it.each([
    ['Codex', { hasClaude: false, hasCodex: true }],
    ['Claude', {}],
  ])('stands on none where the account has %s alone', async (_, has) => {
    const { tree, unmount } = await show(has);
    for (const title of [WITH_CODEX, WITH_CLAUDE]) {
      const row = await rowOf(tree, title);
      expect(within(row).queryByTitle(/^(Claude|Codex)$/)).toBeNull();
      expect(said(row).join()).not.toMatch(/Claude|Codex/);
    }
    unmount();
  });

  it('waits on the person while the account is not signed in to it', async () => {
    const { user, tree, unmount } = await show({ hasCodex: true });
    await user.click(await tree.findByText(WITH_CODEX));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    const id = tabs()[0]?.id ?? '';
    const fails = (code: 'codex_signed_out' | 'codex_server_failed') =>
      act(() =>
        useTerminalStore.getState().updateTab(id, { phase: 'failed', error: apiError(code, 'no') }),
      );
    fails('codex_signed_out');
    expect(said(await rowOf(tree, WITH_CODEX))).toContain('等你回答');
    fails('codex_server_failed');
    expect(said(await rowOf(tree, WITH_CODEX))).toContain('無法開啟');
    unmount();
  });
});

describe('a sub-session with the other agent', () => {
  const CLAUDES = { title: WITH_CLAUDE, session: personalConversation(1), name: 'Claude' };
  const CODEXS = { title: WITH_CODEX, session: personalConversation(10), name: 'Codex' };

  afterEach(() => useSubSessionStore.setState({ links: {} }));

  it.each([
    ['Claude', CLAUDES, CODEXS],
    ['Codex', CODEXS, CLAUDES],
  ])(
    'stands under the conversation that started it, by its own mark: one of %s',
    async (_, parent, child) => {
      const { tree, unmount } = await show({ hasCodex: true });
      await rowOf(tree, child.title);
      act(() => keepLink(child.session, { parent: parent.session, title: child.title, at: 1 }));
      const above = await rowOf(tree, parent.title);
      const under = await rowOf(tree, child.title);
      const rows = tree.getAllByRole('row');
      expect(rows.indexOf(under)).toBe(rows.indexOf(above) + 1);
      const level = (row: HTMLElement) => Number(row.getAttribute('aria-level'));
      expect(level(under)).toBe(level(above) + 1);
      for (const [row, { title, name }] of [
        [above, parent],
        [under, child],
      ] as const) {
        expect(said(row).slice(0, 2)).toEqual([title, name]);
        expect(within(row).getByTitle(name)).toBeVisible();
      }
      unmount();
    },
  );
});

describe('one whose terminal asks the person something before it begins', () => {
  it('says that it waits there, until they answered', async () => {
    const { user, tree, unmount } = await show({ hasCodex: true });
    await user.click(await tree.findByText(WITH_CODEX));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    const id = tabs()[0]?.id ?? '';
    const row = () =>
      tree.getAllByRole('row').find((each) => each.dataset.tab === id) as HTMLElement;
    const startPrompt = { title: 'Is this a project you created or one you trust?' };
    act(() => {
      useTerminalStore.getState().updateTab(id, { phase: 'ready' });
      showChat(id, { phase: 'starting', pane: 'terminal', startPrompt });
    });
    expect(said(row())).toContain('在電腦的終端機等你');
    act(() => patchChat(id, { phase: 'active', pane: 'chat', startPrompt: null }));
    expect(said(row())).not.toContain('在電腦的終端機等你');
    unmount();
  });
});

describe('what is offered for one', () => {
  it.each([
    [WITH_CODEX, false],
    [WITH_CLAUDE, true],
  ])('is the same with either, but for going on in 桌面版: %s', async (title, isClaude) => {
    const { user, tree, unmount } = await show({ hasCodex: true });
    (await rowOf(tree, title)).focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    const menu = within(await screen.findByRole('menu'));
    const alike = ['接續對話', '重新命名', '複製工作階段 ID', /^複製成新對話/, /^刪除對話/];
    for (const name of alike) expect(menu.getByRole('menuitem', { name })).toBeInTheDocument();
    const inDesktop = menu.queryAllByRole('menuitem', { name: /^在桌面版繼續/ });
    expect(inDesktop).toHaveLength(isClaude ? 1 : 0);
    unmount();
  });

  it('takes one up without looking where else it is open, which harms Claude’s alone', async () => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const call = vi.spyOn(connection.client, 'call');
    const looked = () => call.mock.calls.filter(([method]) => method === 'conversations.inUse');
    const { user, tree, unmount } = await show({ hasCodex: true }, connection);
    await user.click(await tree.findByText(WITH_CODEX));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(looked()).toEqual([]);
    unmount();
  });

  it.each([
    [WITH_CODEX, 'codex resume'],
    [WITH_CLAUDE, 'claude --resume'],
  ])('names the command that goes on with it in a terminal: %s', async (title, command) => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const real = connection.client.call.bind(connection.client);
    vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
      const answer = await real(method, params as never);
      if (method !== 'conversations.index') return answer as never;
      const index = answer as ConversationIndex;
      const projects = index.projects.map((project) => ({ ...project, isLinuxOnly: true }));
      return { ...index, projects } as never;
    });
    const { user, tree, unmount } = await show({ hasCodex: true }, connection);
    await user.click(await tree.findByText(title));
    const said = await screen.findByRole('alertdialog', { name: '這段對話只在帳號的沙箱裡' });
    expect(within(said).getByRole('button', { name: '複製指令' })).toBeInTheDocument();
    expect(said).toHaveTextContent(`只能在沙箱的終端機用 ${command} 接續。`);
    expect(tabs()).toEqual([]);
    unmount();
  });
});

describe('one that goes on in a terminal beside its chat', () => {
  const APP = '/Users/me/Developer/app';
  const TREE = `${APP}/.claude/worktrees/fix`;

  /** Its terminal, working in a worktree of the project, beside its chat. */
  async function goOn(connection?: Parameters<typeof show>[1]) {
    const shown = await show({ hasCodex: true }, connection);
    await shown.user.click(await shown.tree.findByText(WITH_CODEX));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    const session = tabs()[0]?.resume ?? '';
    act(() => {
      openTerminalTab(2, 'shell', APP, {
        continues: { provider: 'codex', session, folder: TREE },
      });
    });
    const row = await shown.tree.findByRole('row', { name: /^終端機/ });
    return { ...shown, session, row };
  }

  it('has the folder it works in to copy, and nothing that is the conversation’s own', async () => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const copyText = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
    const { user, row, menuOf, unmount } = await goOn(connection);
    const menu = await menuOf(row);
    for (const name of ['重新命名', '複製工作階段 ID', /^刪除對話/]) {
      expect(menu.queryByRole('menuitem', { name })).toBeNull();
    }
    await user.click(menu.getByRole('menuitem', { name: '複製資料夾路徑' }));
    expect(copyText).toHaveBeenCalledWith(TREE);
    unmount();
  });

  it('is seen there as it is in its chat', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const { session, unmount } = await goOn();
    const seenAt = () => useSidebarStore.getState().seen[ids.personal]?.at[session];
    const seen = useSidebarStore.getState().seen[ids.personal] ?? { since: 1, at: {} };
    act(() =>
      useSidebarStore.setState({ seen: { [ids.personal]: { ...seen, at: { [session]: 1 } } } }),
    );
    act(() => void window.dispatchEvent(new Event('focus')));
    expect(seenAt()).toBeGreaterThan(1);
    unmount();
  });
});

describe('beside an open 桌面版', () => {
  it('takes one with Codex up at once, and asks first before one with Claude', async () => {
    const { user, tree, unmount } = await show({ hasCodex: true });
    await user.click(await tree.findByText('登入逾時的錯誤訊息'));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(tabs()[0]).toMatchObject({ kind: 'claude', provider: 'codex' });
    expect(question()).toBeNull();

    useTerminalStore.getState().closeAll();
    await user.click(await tree.findByText('整理這週的會議記錄'));
    await waitFor(() => expect(question()).not.toBeNull());
    expect(tabs()).toEqual([]);
    unmount();
  });

  it('starts one in a folder at once where the account has Codex alone', async () => {
    const { user, tree, unmount } = await show({ hasClaude: false, hasCodex: true });
    const folder = await tree.findByRole('row', { name: /^dotfiles，/ });
    await user.click(within(folder).getByTitle(NEW));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(tabs()[0]).toMatchObject({ provider: 'codex' });

    useTerminalStore.getState().closeAll();
    folder.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    const menu = within(await screen.findByRole('menu'));
    await user.click(menu.getByRole('menuitem', { name: NEW }));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(question()).toBeNull();
    unmount();
  });

  it('starts one with whom the person last chose in the folder, and says whom', async () => {
    const { user, tree, unmount } = await show({ hasCodex: true });
    const folder = await tree.findByRole('row', { name: /^dotfiles，/ });
    act(() => rememberProvider(ids.personal, DOTFILES, 'codex'));
    await user.click(await within(folder).findByTitle(NEW_CODEX));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(tabs()[0]).toMatchObject({ provider: 'codex' });
    expect(question()).toBeNull();

    act(() => useTerminalStore.getState().closeAll());
    act(() => rememberProvider(ids.personal, DOTFILES, 'claude'));
    await user.click(within(folder).getByTitle(NEW_CLAUDE));
    await waitFor(() => expect(question()).not.toBeNull());
    expect(tabs()).toEqual([]);
    unmount();
  });

  it('opens a folder’s conversations with Codex without asking either', async () => {
    const { user, tree, unmount } = await show({ hasCodex: true });
    const folder = await tree.findByRole('row', { name: /^dotfiles，/ });
    folder.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    const menu = within(await screen.findByRole('menu'));
    await user.click(menu.getByRole('menuitem', { name: /^開啟全部對話/ }));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(tabs()[0]).toMatchObject({ provider: 'codex' });
    expect(question()).toBeNull();
    unmount();
  });
});

describe('a folder’s menu where the account has both', () => {
  it('starts one with either by name, and the folder keeps whom', async () => {
    const { user, tree, menuOf, unmount } = await show({ hasCodex: true });
    const folder = await tree.findByRole('row', { name: /^dotfiles，/ });
    expect(await within(folder).findByTitle(NEW_CLAUDE)).toBeInTheDocument();
    const menu = await menuOf(folder);
    expect(menu.getAllByRole('menuitem', { name: /新/ }).map((row) => row.textContent)).toEqual([
      NEW_CLAUDE,
      NEW_CODEX,
    ]);
    await user.click(menu.getByRole('menuitem', { name: NEW_CODEX }));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(tabs()[0]).toMatchObject({ provider: 'codex', cwd: DOTFILES });
    expect(providerToStart({ id: ids.personal, hasCodex: true }, DOTFILES)).toBe('codex');
    expect(within(folder).getByTitle(NEW_CODEX)).toBeInTheDocument();
    unmount();
  });

  it('keeps whom only once it opens: not when the person thinks better of it', async () => {
    const { user, tree, menuOf, unmount } = await show({ hasCodex: true });
    const folder = await tree.findByRole('row', { name: /^dotfiles，/ });
    act(() => rememberProvider(ids.personal, DOTFILES, 'codex'));
    const menu = await menuOf(folder);
    await user.click(await menu.findByRole('menuitem', { name: NEW_CLAUDE }));
    const asked = await screen.findByRole('alertdialog', { name: BOTH });
    await user.click(within(asked).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(question()).toBeNull());
    expect(tabs()).toEqual([]);
    expect(within(folder).getByTitle(NEW_CODEX)).toBeInTheDocument();
    unmount();
  });

  it('opens those with one agent alone, from behind its row', async () => {
    const { user, tree, menuOf, unmount } = await show({ hasCodex: true });
    const menu = await menuOf(await tree.findByRole('row', { name: /^app，/ }));
    const row = await menu.findByRole('menuitem', { name: '開啟全部對話，共 2 段' });
    expect(row).toHaveAttribute('aria-haspopup', 'menu');
    await user.click(row);
    const choices = within(await screen.findByRole('menu', { name: /^開啟全部對話/ }));
    const said = choices.getAllByRole('menuitem').map((one) => one.getAttribute('aria-label'));
    expect(said).toEqual([
      '開啟全部對話，共 2 段',
      '開啟 Claude 對話，共 1 段',
      '開啟 Codex 對話，共 1 段',
    ]);
    await user.click(choices.getByRole('menuitem', { name: /^開啟 Codex/ }));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(tabs()[0]).toMatchObject({ provider: 'codex' });
    // 桌面版 is Claude's: nothing to ask about it.
    expect(question()).toBeNull();
    expect(Object.values(useOpenRuns.getState().runs)).toMatchObject([
      { agent: 'codex', total: 1 },
    ]);
    unmount();
  });

  it('goes on opening those with one while those with the other close', async () => {
    const { user, tree, menuOf, unmount } = await show({ hasCodex: true });
    const folder = await tree.findByRole('row', { name: /^app，/ });
    const choose = async (all: RegExp, one: RegExp) => {
      const menu = await menuOf(folder);
      await user.click(await menu.findByRole('menuitem', { name: all }));
      await user.click(await screen.findByRole('menuitem', { name: one }));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    };
    act(() => {
      const id = openTerminalTab(2, 'claude', '/Users/me/Developer/app', { chat: true });
      useTerminalStore.getState().updateTab(id, { phase: 'ready' });
      showChat(id);
    });
    await choose(/^開啟全部對話/, /^開啟 Codex/);
    await waitFor(() => expect(tabs()).toHaveLength(2));
    const runs = () => Object.values(useOpenRuns.getState().runs);
    expect(runs()).toHaveLength(1);
    await choose(/^關閉全部對話/, /^關閉 Claude/);
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(tabs()).toMatchObject([{ provider: 'codex' }]);
    expect(runs()).toHaveLength(1);
    unmount();
  });

  it.each([
    ['Codex', { hasClaude: false, hasCodex: true }],
    ['Claude', {}],
  ])('is as it always was where it has %s alone', async (_, has) => {
    const { tree, menuOf, unmount } = await show(has);
    const folder = await tree.findByRole('row', { name: /^app，/ });
    expect(within(folder).getByTitle(NEW)).toBeInTheDocument();
    const menu = await menuOf(folder);
    expect(menu.getAllByRole('menuitem', { name: /新/ }).map((row) => row.textContent)).toEqual([
      NEW,
    ]);
    const row = menu.getByRole('menuitem', { name: /^開啟全部對話，共/ });
    expect(row).not.toHaveAttribute('aria-haspopup');
    unmount();
  });
});

describe('a folder’s conversations opened at once', () => {
  it('leaves Codex’s where it needs its sign-in, says so, and opens Claude’s', async () => {
    const { user, tree, menuOf, unmount } = await show({ hasCodex: true });
    const menu = await menuOf(await tree.findByRole('row', { name: /^app，/ }));
    await user.click(await menu.findByRole('menuitem', { name: /^開啟全部對話/ }));
    const choices = within(await screen.findByRole('menu', { name: /^開啟全部對話/ }));
    await user.click(choices.getByRole('menuitem', { name: /^開啟全部對話/ }));
    const asked = await screen.findByRole('alertdialog', { name: '要開啟 2 段對話嗎？' });
    await user.click(within(asked).getByRole('button', { name: '開啟 2 段' }));
    await waitFor(() => expect(tabs()).toHaveLength(2));
    const idOf = (provider?: 'codex') => tabs().find((tab) => tab.provider === provider)?.id ?? '';
    act(() => {
      const { updateTab } = useTerminalStore.getState();
      updateTab(idOf('codex'), { phase: 'failed', error: apiError('codex_signed_out', 'nobody') });
      updateTab(idOf(), { phase: 'ready' });
      showChat(idOf());
    });
    await waitFor(() =>
      expect(toastQueue.visibleToasts[0]?.content).toMatchObject({
        title: 'Codex 需要登入',
        description: '已開啟 1 段，還有 1 段沒有開啟。請登入 Codex，再試一次。',
      }),
    );
    unmount();
  });

  it('calls none with Codex slow while Codex is still being installed', async () => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const { user, tree, menuOf, queryClient, unmount } = await show({ hasCodex: true }, connection);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    const menu = await menuOf(await tree.findByRole('row', { name: /^dotfiles，/ }));
    await user.click(await menu.findByRole('menuitem', { name: /^開啟全部對話/ }));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    const id = tabs()[0]?.id ?? '';
    vi.useFakeTimers();
    act(() => {
      connection.scenarios.codex.play(2, 'installing');
      const host = liveHost({ id }, { engine: 'daemon', provider: 'codex', terminal: null });
      holdChatHost(id, host, fakeClient().client);
    });
    await act(() => vi.advanceTimersByTimeAsync(2 * UP_WITHIN_MS));
    expect(Object.values(useOpenRuns.getState().runs)).toMatchObject([{ total: 1, done: 0 }]);
    act(() => connection.scenarios.codex.play(2, 'signedIn'));
    await act(() => vi.advanceTimersByTimeAsync(UP_WITHIN_MS));
    expect(toastQueue.visibleToasts[0]?.content).toMatchObject({
      title: '1 段對話沒能開啟',
      description: '等了兩分鐘還沒啟動好的：「fish 的補全設定」。',
    });
    unmount();
  });
});
