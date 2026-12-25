// The row under the box in a conversation with Codex: it leaves out what is Claude's alone, and
// what the app does not do with Codex yet.
import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { MOCK_CODEX_MODELS } from '@/ipc/mock/codex/models';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatState } from './chatModel';
import { useChatStore } from './chatStore';
import { patchChat, setRunning, showChat } from './chatTestKit';
import { switchEffort } from './effortSwitch';
import { modelRows } from './modelCatalog';
import { switchModel } from './modelSwitch';
import { type FooterPanel, PromptFooter } from './PromptFooter';
import { NO_MODES, switchTier } from './sessionModes';

vi.mock('./modelSwitch', () => ({ switchModel: vi.fn() }));
vi.mock('./effortSwitch', () => ({ switchEffort: vi.fn() }));
vi.mock('./sessionModes', async (original) => ({
  ...(await original<typeof import('./sessionModes')>()),
  switchTier: vi.fn(),
}));

const SLOT = 2;
/** A project account 2 can open, which a worktree could be made of. */
const PROJECT = '/Users/me/Developer/dotfiles';
const [FIRST, OTHER] = MOCK_CODEX_MODELS.map(({ id }) => id) as [string, string];
/** What the daemon says of a conversation with Codex. */
const ON_CODEX: Partial<ChatState> = {
  model: FIRST,
  effort: 'medium',
  modelChoices: modelRows(MOCK_CODEX_MODELS),
  efforts: ['low', 'medium', 'high', 'xhigh'],
};

let tab = '';
let dispose = () => {};

function Footer() {
  const [panel, setPanel] = useState<FooterPanel>(null);
  return <PromptFooter tabId={tab} panel={panel} onPanelChange={setPanel} readDraft={() => null} />;
}

/** A new conversation with `provider` in an account signed in to both, and to both engines. */
async function footer(provider: Provider, patch: Partial<ChatState> = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(SLOT, 'both');
  connection.scenarios.codex.play(SLOT, 'signedIn');
  tab = useTerminalStore.getState().openTab(SLOT, 'claude', PROJECT, { chat: true, provider });
  showChat(tab, {
    engine: { choice: null, inUse: 'cli', isSwitching: false },
    ...(provider === 'codex' ? ON_CODEX : {}),
    ...patch,
  });
  const view = renderWithProviders(<Footer />, { connection });
  dispose = view.unmount;
  await screen.findByRole('button', { name: /^程式助手/ });
  await waitFor(() => expect(view.queryClient.isFetching()).toBe(0));
  return view;
}

beforeEach(() => {
  vi.mocked(switchModel).mockReset().mockResolvedValue({ status: 'done' });
  vi.mocked(switchEffort).mockReset().mockResolvedValue({ status: 'done' });
  vi.mocked(switchTier).mockReset().mockResolvedValue({ status: 'done' });
});

afterEach(() => {
  dispose();
  dispose = () => {};
  act(() => useTerminalStore.getState().closeAll());
  useChatStore.setState({ chats: {}, viewers: {} });
});

const engine = () => screen.queryByRole('button', { name: /^對話引擎/ });
const worktree = () => screen.queryByRole('checkbox', { name: 'Worktree' });

describe('the row under the box', () => {
  it('has the engine and the worktree with Claude', async () => {
    await footer('claude');
    expect(engine()).toBeVisible();
    expect(worktree()).toBeInTheDocument();
  });

  it('has the worktree alone with Codex', async () => {
    await footer('codex');
    expect(engine()).toBeNull();
    expect(worktree()).toBeInTheDocument();
  });
});

describe('the model menu', () => {
  type User = Awaited<ReturnType<typeof footer>>['user'];
  const button = () => screen.getByRole('button', { name: /GPT Mock Codex/ });
  const open = async (user: User) => {
    await user.click(button());
    return screen.findByRole('menu');
  };
  const submenu = async (user: User, name: RegExp) => {
    await user.click(screen.getByRole('menuitem', { name }));
    return waitFor(() => {
      const [, menu] = screen.getAllByRole('menu');
      expect(menu).toBeDefined();
      return menu as HTMLElement;
    });
  };
  const efforts = (user: User) => submenu(user, /^思考強度/);

  it('has only what Codex has', async () => {
    const { user } = await footer('codex');
    const menu = await open(user);
    expect(within(menu).getAllByRole('menuitemradio')).toHaveLength(MOCK_CODEX_MODELS.length);
    expect(within(menu).getByText('模型 · 此資料夾')).toBeVisible();
    // The efforts are all that comes after: no fast mode, no output style, no model by its id.
    expect(within(menu).queryAllByRole('menuitemcheckbox')).toEqual([]);
    expect(within(menu).getAllByRole('menuitem')).toHaveLength(1);
    expect(within(menu).getAllByRole('separator')).toHaveLength(1);
    const levels = await efforts(user);
    expect(within(levels).getAllByRole('menuitemradio')).toHaveLength(4);
    expect(screen.queryByText('Ultracode')).toBeNull();
    expect(within(levels).queryByRole('separator')).toBeNull();
  });

  it('keeps all of it with Claude', async () => {
    const { user } = await footer('claude');
    await user.click(screen.getByRole('button', { name: /Opus/ }));
    await screen.findByRole('menu');
    expect(screen.getByText('模型 · 新對話也會沿用')).toBeVisible();
    for (const name of [/^更多模型/, /^輸出風格/]) {
      expect(screen.getByRole('menuitem', { name })).toBeInTheDocument();
    }
    expect(screen.getByRole('menuitemcheckbox', { name: /^快速模式/ })).toBeInTheDocument();
    await efforts(user);
    expect(screen.getByRole('menuitemcheckbox', { name: 'Ultracode' })).toBeInTheDocument();
  });

  it('lists one that is in no list under its name, and nothing to type', async () => {
    const { user } = await footer('codex', { model: 'gpt-mock-old' });
    await user.click(screen.getByRole('button', { name: /gpt-mock-old/ }));
    await user.click(await screen.findByRole('menuitem', { name: /^更多模型/ }));
    expect(await screen.findByRole('menuitemradio', { name: 'gpt-mock-old' })).toBeChecked();
    expect(screen.queryByRole('menuitem', { name: /編號/ })).toBeNull();
  });

  it('asks the account’s Codex while the conversation lists none', async () => {
    const { connection, user } = await footer('codex', { modelChoices: [], efforts: null });
    const call = vi.spyOn(connection.client, 'call');
    const menu = await open(user);
    for (const { label } of MOCK_CODEX_MODELS) {
      expect(await within(menu).findByText(label)).toBeVisible();
    }
    await waitFor(() =>
      expect(call.mock.calls.map(([method]) => method)).toContain('codex.models'),
    );
    expect(call.mock.calls.map(([method]) => method)).not.toContain('claude.models');
  });

  it('takes another model and effort during a turn, and says from when on', async () => {
    const { user } = await footer('codex');
    act(() => setRunning(tab, true));
    const menu = await open(user);
    expect(within(menu).getByText('模型 · 下一則訊息起生效')).toBeVisible();
    await user.click(within(menu).getByRole('menuitemradio', { name: /mini/ }));
    expect(switchModel).toHaveBeenCalledWith(tab, OTHER);

    // It waits for the turn to end: the button has it already, and another may still be picked.
    act(() => patchChat(tab, { switchingModel: OTHER }));
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    await user.hover(button());
    expect(await screen.findByRole('tooltip')).toHaveTextContent(
      '下一則訊息起使用 GPT Mock Codex mini · Medium',
    );
    await open(user);
    const levels = await efforts(user);
    expect(within(levels).getByText('思考強度 · 下一則訊息起生效')).toBeVisible();
    await user.click(within(levels).getByRole('menuitemradio', { name: 'Low' }));
    expect(switchEffort).toHaveBeenCalledWith(tab, 'low');
  });

  it('marks the effort the model goes at by itself', async () => {
    const { user } = await footer('codex', { effort: 'high' });
    await open(user);
    const levels = await efforts(user);
    const marked = within(levels)
      .getAllByRole('menuitemradio')
      .filter((row) => within(row).queryByText('預設'));
    expect(marked.map((row) => row.textContent)).toEqual(['Medium預設']);
    expect(within(levels).getByRole('menuitemradio', { name: 'High' })).toBeChecked();
  });

  describe('with a model of several speeds', () => {
    const tiers = MOCK_CODEX_MODELS[0]?.tiers ?? [];
    const atSpeed = (tier: string | null, isSwitchingTier = false): Partial<ChatState> => ({
      modes: { ...NO_MODES, tiers, tier, isSwitchingTier },
    });

    it('lists them after the standard one, and says which costs more', async () => {
      const { user } = await footer('codex', atSpeed(null));
      await open(user);
      expect(screen.getByRole('menuitem', { name: /^速度/ })).toHaveTextContent('速度標準');
      const speeds = await submenu(user, /^速度/);
      expect(within(speeds).getByText('速度 · 這段對話')).toBeVisible();
      const rows = within(speeds).getAllByRole('menuitemradio');
      expect(rows.map((row) => row.textContent)).toEqual([
        '標準',
        'Fast額度會用得比較快',
        'FlexSlower, for work that can wait',
      ]);
      expect(rows[0]).toBeChecked();
      expect(within(speeds).getByTitle('1.5x speed, increased usage')).toBeVisible();
      await user.click(rows[1] as HTMLElement);
      expect(switchTier).toHaveBeenCalledExactlyOnceWith(tab, 'priority');
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    });

    it('shows the one in use on the button, and goes back to the standard one', async () => {
      const { user } = await footer('codex', atSpeed('priority'));
      expect(within(button()).getByRole('img', { name: '速度：Fast' })).toBeVisible();
      await open(user);
      const speeds = await submenu(user, /^速度Fast/);
      expect(within(speeds).getByRole('menuitemradio', { name: /^Fast/ })).toBeChecked();
      await user.click(within(speeds).getByRole('menuitemradio', { name: /^Fast/ }));
      expect(switchTier).not.toHaveBeenCalled();
      await open(user);
      await user.click(
        within(await submenu(user, /^速度/)).getByRole('menuitemradio', { name: '標準' }),
      );
      expect(switchTier).toHaveBeenCalledExactlyOnceWith(tab, 'default');
      act(() => patchChat(tab, atSpeed(null)));
      expect(within(button()).queryByRole('img')).toBeNull();
    });

    it('says from when on, while a turn runs at another', async () => {
      const { user } = await footer('codex', atSpeed('priority', true));
      act(() => setRunning(tab, true));
      await user.hover(button());
      expect(await screen.findByRole('tooltip')).toHaveTextContent(
        '下一則訊息起使用 GPT Mock Codex · Medium · Fast',
      );
      await open(user);
      const speeds = await submenu(user, /^速度/);
      expect(within(speeds).getByText('速度 · 下一則訊息起生效')).toBeVisible();
      await user.keyboard('{Escape}{Escape}');
      act(() => patchChat(tab, atSpeed(null, true)));
      await user.unhover(button());
      await user.hover(button());
      expect(await screen.findByRole('tooltip')).toHaveTextContent('· 標準速度');
    });

    it('says when it was not taken', async () => {
      vi.mocked(switchTier).mockResolvedValue({ status: 'failed', refusal: null });
      const { user } = await footer('codex', atSpeed(null));
      await open(user);
      const speeds = await submenu(user, /^速度/);
      await user.click(within(speeds).getByRole('menuitemradio', { name: /^Fast/ }));
      expect(await screen.findByText('無法把速度改為「Fast」')).toBeVisible();
    });
  });

  it('is not there before there is a model to name', async () => {
    await footer('codex', { model: null, effort: null, efforts: null });
    expect(screen.queryByRole('button', { name: /GPT|Medium/ })).toBeNull();
    for (const one of screen.getAllByRole('button')) expect(one).toHaveAccessibleName();
    act(() => patchChat(tab, { model: FIRST }));
    expect(button()).toBeVisible();
  });
});
