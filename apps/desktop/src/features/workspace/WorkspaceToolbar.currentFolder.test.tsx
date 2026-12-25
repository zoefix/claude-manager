import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { SHORTCUTS } from '@/app/shortcuts';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { forgetFolderPrefs, readFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { rememberProvider } from '@/features/claudeChat/prefs/startProvider';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { noteFolder } from './currentFolder';
import { useOpenTab } from './useOpenTab';
import { WorkspaceToolbar } from './WorkspaceToolbar';

function Toolbar({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  return <WorkspaceToolbar view={view} actions={actions} tabs={tabs} />;
}

describe('the workspace’s ⋯ menu', () => {
  const website = '/Users/me/Developer/website';
  afterEach(() => {
    useTerminalStore.getState().closeAll();
    forgetFolderPrefs();
  });

  it('opens a conversation and a shell in the current folder, and names it', async () => {
    noteFolder(1, website);
    const view = sampleInstance('work');
    const { user, unmount } = renderWithProviders(<Toolbar view={view} />);
    const choose = async (name: RegExp) => {
      await user.click(await screen.findByRole('button', { name: '更多動作' }));
      const menu = await screen.findByRole('menu', { name: '更多動作' });
      await within(menu).findByText('website');
      await user.click(within(menu).getByRole('menuitem', { name }));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    };
    await choose(/^新增 Claude 對話/);
    await choose(/^新增 Shell/);
    expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
      { slot: 1, kind: 'claude', cwd: website },
      { slot: 1, kind: 'shell', cwd: website },
    ]);
    // With one agent alone nobody chose any.
    expect(readFolderPrefs(view.instance.id, website).provider).toBeUndefined();
    unmount();
  });

  it('offers each agent the account has, the keys being for the one the folder had last', async () => {
    noteFolder(1, website);
    const sample = sampleInstance('work');
    const view = { ...sample, instance: { ...sample.instance, hasCodex: true } };
    rememberProvider(view.instance.id, website, 'codex');
    const { user, unmount } = renderWithProviders(<Toolbar view={view} />);
    await user.click(await screen.findByRole('button', { name: '更多動作' }));
    const menu = await screen.findByRole('menu', { name: '更多動作' });
    const codex = await within(menu).findByRole('menuitem', { name: /^新增 Codex 對話/ });
    const claude = within(menu).getByRole('menuitem', { name: /^新增 Claude 對話/ });
    expect(claude.nextElementSibling).toBe(codex);
    expect(claude).not.toHaveTextContent(SHORTCUTS.claudeTab.display);
    expect(codex).toHaveTextContent(SHORTCUTS.claudeTab.display);
    await user.click(codex);
    expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
      { slot: 1, kind: 'claude', cwd: website, provider: 'codex' },
    ]);
    unmount();
  });
});
