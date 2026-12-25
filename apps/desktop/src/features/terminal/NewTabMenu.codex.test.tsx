// Codex in the ＋ menu: there for an account that has it, once the background service says it runs
// it, and nowhere to be seen otherwise.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SHORTCUTS } from '@/app/shortcuts';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { providerToStart, rememberProvider } from '@/features/claudeChat/prefs/startProvider';
import { useWorktreeStore } from '@/features/claudeChat/worktree/worktreeStore';
import { useCodexSupport } from '@/features/codexAccount/useCodexSupport';
import { keepFolderNotes, noteFolder } from '@/features/workspace/currentFolder';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NewTabMenu } from './NewTabMenu';
import { useTerminalStore } from './terminalStore';

vi.mock('@/features/codexAccount/useCodexSupport', () => ({ useCodexSupport: vi.fn(() => true) }));

const SLOT = sampleInstance('work').instance.slot;
const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const CLAUDE = '新增 Claude 對話';
const CODEX = '新增 Codex 對話';

function account(has: { hasClaude?: boolean; hasCodex?: boolean }): InstanceView {
  const view = sampleInstance('work');
  return { ...view, instance: { ...view.instance, ...has } };
}

const words = (menu: HTMLElement) =>
  within(menu)
    .getAllByRole('menuitem')
    .map((item) => (item.querySelector('.name') ?? item.querySelector('.label'))?.textContent);

async function openMenu(view: InstanceView) {
  const rendered = renderWithProviders(<NewTabMenu view={view} />);
  await rendered.user.click(await screen.findByRole('button', { name: '新增對話或 Shell' }));
  const menu = await screen.findByRole('menu');
  await within(menu).findAllByText('app');
  return { ...rendered, menu };
}

const opened = () => Object.values(useTerminalStore.getState().tabs);

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useTerminalStore.setState({ recentFolders: [] });
  forgetFolderPrefs();
  keepFolderNotes(new Set());
  vi.mocked(useCodexSupport).mockReturnValue(true);
});

describe('a new conversation with Codex', () => {
  it('has its own item right after Claude’s in an account with both', async () => {
    const { menu, user, unmount } = await openMenu(account({ hasCodex: true }));
    expect(words(menu).slice(0, 4)).toEqual([
      CLAUDE,
      CODEX,
      `${CLAUDE}（Worktree）`,
      `${CODEX}（Worktree）`,
    ]);
    await user.click(within(menu).getByRole('menuitem', { name: new RegExp(`^${CODEX}(?!（)`) }));
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    expect(opened()[0]).toMatchObject({ kind: 'claude', provider: 'codex' });
    unmount();
  });

  it('leaves Claude’s item opening Claude', async () => {
    const { menu, user, unmount } = await openMenu(account({ hasCodex: true }));
    await user.click(within(menu).getByRole('menuitem', { name: new RegExp(`^${CLAUDE}(?!（)`) }));
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    expect(opened()[0]).not.toHaveProperty('provider');
    unmount();
  });

  it('is what the folder starts with next once the person chose it there, keys and all', async () => {
    const view = account({ hasCodex: true });
    noteFolder(SLOT, APP);
    const first = await openMenu(view);
    const keys = (menu: HTMLElement, name: string) =>
      within(menu)
        .getByRole('menuitem', { name: new RegExp(`^${name}(?!（)`) })
        .querySelector('kbd')?.textContent;
    expect(keys(first.menu, CLAUDE)).toBe(SHORTCUTS.claudeTab.display);
    expect(keys(first.menu, CODEX)).toBeUndefined();
    await first.user.click(
      within(first.menu).getByRole('menuitem', { name: new RegExp(`^${CODEX}(?!（)`) }),
    );
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    expect(opened()[0]).toMatchObject({ cwd: APP, provider: 'codex' });
    first.unmount();

    const { menu, unmount } = await openMenu(view);
    expect(keys(menu, CODEX)).toBe(SHORTCUTS.claudeTab.display);
    expect(keys(menu, CLAUDE)).toBeUndefined();
    // Another folder goes on as before.
    expect(
      within(menu).getByRole('menuitem', { name: '在這臺電腦上新增 Claude 對話' }),
    ).toBeVisible();
    unmount();
  });

  it('goes by each folder’s own in the list of recent ones', async () => {
    const view = account({ hasCodex: true });
    noteFolder(SLOT, APP);
    useTerminalStore.setState({ recentFolders: [APP, WEBSITE] });
    rememberProvider(view.instance.id, WEBSITE, 'codex');
    const { menu, user, unmount } = await openMenu(view);
    await user.click(within(menu).getByRole('menuitem', { name: /^website/ }));
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    expect(opened()[0]).toMatchObject({ cwd: WEBSITE, provider: 'codex' });
    // Opening it is no choice of an agent: the other folder still has none.
    expect(providerToStart(view.instance, APP)).toBe('claude');
    unmount();
  });

  it.each<[string, Parameters<typeof account>[0], boolean]>([
    ['the account does not have it', {}, true],
    ['the background service does not run it', { hasCodex: true }, false],
  ])('is not there while %s', async (_why, has, isSupported) => {
    vi.mocked(useCodexSupport).mockReturnValue(isSupported);
    const { menu, unmount } = await openMenu(account(has));
    expect(words(menu)[0]).toBe(CLAUDE);
    expect(within(menu).queryByText(/Codex/)).toBeNull();
    unmount();
  });

  it('starts in a worktree too, and is what the folder starts with next', async () => {
    const view = account({ hasCodex: true });
    noteFolder(SLOT, APP);
    const { menu, user, unmount } = await openMenu(view);
    const item = within(menu).getByRole('menuitem', { name: new RegExp(`^${CODEX}（Worktree）`) });
    await user.click(item);
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    const [tab] = opened();
    expect(tab).toMatchObject({ kind: 'claude', cwd: APP, provider: 'codex' });
    expect(useWorktreeStore.getState().tabs[tab?.id ?? '']?.isOn).toBe(true);
    expect(providerToStart(view.instance, APP)).toBe('codex');
    unmount();
  });

  it('is the first in an account with Codex alone, in a worktree or not', async () => {
    const { menu, user, unmount } = await openMenu(account({ hasClaude: false, hasCodex: true }));
    expect(words(menu).slice(0, 2)).toEqual([CODEX, `${CODEX}（Worktree）`]);
    expect(within(menu).queryByText(/Claude/)).toBeNull();
    await user.click(within(menu).getByRole('menuitem', { name: new RegExp(`^${CODEX}(?!（)`) }));
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    expect(opened()[0]?.provider).toBe('codex');
    unmount();
  });
});
