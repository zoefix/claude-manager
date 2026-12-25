import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { rememberProvider } from '@/features/claudeChat/prefs/startProvider';
import { openWorktreeTab, showWorktreeList } from '@/features/claudeChat/worktree/worktreeActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { InstanceView } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useOpenTab } from './useOpenTab';
import { WorkspaceEmpty } from './WorkspaceEmpty';

vi.mock('@/features/claudeChat/worktree/worktreeActions', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/worktree/worktreeActions')>()),
  openWorktreeTab: vi.fn(() => 'tab-new'),
  showWorktreeList: vi.fn(),
}));

const tabsOf = (slot: number) => {
  const { order, tabs } = useTerminalStore.getState();
  return (order[slot] ?? []).flatMap((id) => tabs[id] ?? []);
};

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useTerminalStore.setState({ recentFolders: [] });
  forgetFolderPrefs();
  vi.mocked(openWorktreeTab).mockClear();
  vi.mocked(showWorktreeList).mockClear();
});

describe('choosing a folder for a tab', () => {
  it('offers the enclosing shared folder instead of overlapping it, then opens the tab', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    vi.spyOn(connection.host, 'pickFolder').mockResolvedValue(
      '/Users/me/Developer/app/packages/web',
    );
    const { user, unmount } = renderWithProviders(
      <WorkspaceEmpty view={sampleInstance('research')} />,
      { connection },
    );

    await screen.findByRole('button', { name: '新增 Claude 對話' });
    await user.click(screen.getByRole('button', { name: '選擇資料夾…' }));
    const sheet = await screen.findByRole('dialog', {}, { timeout: 3000 });
    expect(within(sheet).getByText(/位於共用資料夾「.*app」裡/)).toBeInTheDocument();

    await user.click(within(sheet).getByRole('button', { name: '改為共用「app」' }));
    await waitFor(async () => {
      const folders = await connection.client.call('folder.list', null);
      const app = folders.find((folder) => folder.path.endsWith('/Developer/app'));
      expect(app?.instances).toContain(ids.research);
    });
    expect(
      (await connection.client.call('folder.list', null)).some((folder) =>
        folder.path.endsWith('/packages/web'),
      ),
    ).toBe(false);
    await waitFor(() =>
      expect(tabsOf(4)).toMatchObject([
        { kind: 'claude', cwd: '/Users/me/Developer/app/packages/web' },
      ]),
    );
    unmount();
  });

  it('opens none when the sheet is put away, or the folder went to another account', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    vi.spyOn(connection.host, 'pickFolder').mockResolvedValue(
      '/Users/me/Developer/app/packages/web',
    );
    const { user, unmount } = renderWithProviders(
      <WorkspaceEmpty view={sampleInstance('research')} />,
      { connection },
    );
    const choose = async () => {
      await user.click(await screen.findByRole('button', { name: '選擇資料夾…' }));
      return within(await screen.findByRole('dialog', {}, { timeout: 3000 }));
    };
    await user.click((await choose()).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    // Personal sees the whole of it already: there is nothing left to ask.
    const sheet = await choose();
    await user.click(sheet.getByRole('checkbox', { name: /Research/ }));
    await user.click(sheet.getByRole('checkbox', { name: /Personal/ }));
    await user.click(sheet.getByRole('button', { name: '共用' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(tabsOf(4)).toEqual([]);
    unmount();
  });
});

function Worktrees({ view }: { view: InstanceView }) {
  const tabs = useOpenTab(view);
  return (
    <>
      <button type="button" disabled={!tabs.isReady} onClick={() => tabs.openWorktree()}>
        worktree tab
      </button>
      <button type="button" disabled={!tabs.isReady} onClick={tabs.showWorktrees}>
        worktree list
      </button>
    </>
  );
}

describe('worktrees from the tab strip', () => {
  const ready = async (name: string) => {
    const button = await screen.findByRole('button', { name });
    await waitFor(() => expect(button).toBeEnabled());
    return button;
  };

  it('start in the folder a new tab would open in', async () => {
    const { user, unmount } = renderWithProviders(<Worktrees view={sampleInstance('work')} />);
    await user.click(await ready('worktree tab'));
    expect(openWorktreeTab).toHaveBeenCalledExactlyOnceWith(1, '/Users/me/Developer/app');
    await user.click(await ready('worktree list'));
    expect(showWorktreeList).toHaveBeenCalledExactlyOnceWith(1, '/Users/me/Developer/app');
    unmount();
  });

  it('are with the agent the folder last had', async () => {
    const work = sampleInstance('work');
    const both = { ...work, instance: { ...work.instance, hasCodex: true } };
    const app = '/Users/me/Developer/app';
    rememberProvider(work.instance.id, app, 'codex');
    const { user, unmount } = renderWithProviders(<Worktrees view={both} />);
    await user.click(await ready('worktree tab'));
    expect(openWorktreeTab).toHaveBeenCalledExactlyOnceWith(1, app, 'codex');
    await user.click(await ready('worktree list'));
    expect(showWorktreeList).toHaveBeenCalledExactlyOnceWith(1, app, 'codex');
    unmount();
  });

  it('ask for a folder when the account has none, and share it first', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const papers = (await connection.client.call('folder.list', null)).find((folder) =>
      folder.instances.includes(ids.research),
    );
    if (!papers) throw new Error('no folder shared with the account');
    await connection.client.call('folder.setAccess', { id: papers.id, instances: [ids.work] });
    const chosen = '/Users/me/Developer/mobile-app';
    const pick = vi.spyOn(connection.host, 'pickFolder').mockResolvedValue(chosen);
    const { user, unmount } = renderWithProviders(<Worktrees view={sampleInstance('research')} />, {
      connection,
    });

    await user.click(await ready('worktree tab'));
    await waitFor(() => expect(openWorktreeTab).toHaveBeenCalledExactlyOnceWith(4, chosen));
    expect(await screen.findByText('已共用「mobile-app」給 Research。')).toBeInTheDocument();
    const shared = (await connection.client.call('folder.list', null)).find(
      (folder) => folder.path === chosen,
    );
    expect(shared?.instances).toEqual([ids.research]);

    // Nothing chosen, nothing opened.
    pick.mockResolvedValue(null);
    vi.mocked(showWorktreeList).mockClear();
    useTerminalStore.setState({ recentFolders: [] });
    await connection.client.call('folder.setAccess', { id: shared?.id ?? '', instances: [] });
    await user.click(await ready('worktree list'));
    await waitFor(() => expect(pick).toHaveBeenCalledTimes(2));
    expect(showWorktreeList).not.toHaveBeenCalled();
    unmount();
  });
});
