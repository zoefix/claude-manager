import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { rememberProvider } from '@/features/claudeChat/prefs/startProvider';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceId } from '@/ipc/types';
import { idleAccount } from '@/test/disks';
import { codexAlone, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { noteFolder } from './currentFolder';
import { WorkspaceEmpty } from './WorkspaceEmpty';
import css from './WorkspaceEmpty.module.css?raw';

afterEach(() => {
  useTerminalStore.getState().closeAll();
  forgetFolderPrefs();
});

describe('an account with nothing open', () => {
  it('starts a conversation on this computer, or in a folder of the person’s choosing', async () => {
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={sampleInstance('work')} />);
    expect(await screen.findByRole('heading', { name: '沒有開啟的對話' })).toBeInTheDocument();
    expect(screen.getByText('對話會在這臺電腦開始，不用選資料夾')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新增 Claude 對話' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '選擇資料夾…' })).toBeInTheDocument();
    expect(screen.queryByText('開啟對話時會自動啟動')).toBeNull();
    unmount();
  });

  it('opens the conversation in the account’s own folder, made on first use', async () => {
    const view = sampleInstance('work');
    const { user, unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    await user.click(await screen.findByRole('button', { name: '新增 Claude 對話' }));
    await waitFor(() =>
      expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
        { slot: view.instance.slot, kind: 'claude' },
      ]),
    );
    const [tab] = Object.values(useTerminalStore.getState().tabs);
    expect(tab?.cwd).toMatch(/\/Claude Manager\/Work$/);
    unmount();
  });

  it('starts one in the folder chosen in the list, and says which', async () => {
    const website = '/Users/me/Developer/website';
    noteFolder(1, website);
    const { user, unmount } = renderWithProviders(<WorkspaceEmpty view={sampleInstance('work')} />);
    expect(await screen.findByText('對話會在「website」開始')).toBeInTheDocument();
    expect(screen.getByTitle('~/Developer/website')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '新增 Claude 對話' }));
    expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
      { slot: 1, kind: 'claude', cwd: website },
    ]);
    unmount();
  });

  it('offers one with whom the person last chose in the folder', async () => {
    const website = '/Users/me/Developer/website';
    noteFolder(1, website);
    const sample = sampleInstance('work');
    const view = { ...sample, instance: { ...sample.instance, hasCodex: true } };
    rememberProvider(view.instance.id, website, 'codex');
    const { user, unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    await user.click(await screen.findByRole('button', { name: '新增 Codex 對話' }));
    expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
      { cwd: website, provider: 'codex' },
    ]);
    unmount();
  });

  it.each([
    [null, '新增 Claude 對話', '新增 Codex 對話', 'codex'],
    ['codex', '新增 Codex 對話', '新增 Claude 對話', undefined],
  ] as const)(
    'offers both where the account has both, after %s',
    async (last, first, other, opens) => {
      const sample = sampleInstance('work');
      const view = { ...sample, instance: { ...sample.instance, hasCodex: true } };
      const website = '/Users/me/Developer/website';
      noteFolder(1, website);
      if (last) rememberProvider(view.instance.id, website, last);
      const { user, unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
      const second = await screen.findByRole('button', { name: other });
      const names = screen.getAllByRole('button').map((button) => button.textContent);
      expect(names).toEqual([first, other, '選擇資料夾…']);
      await user.click(second);
      const [tab] = Object.values(useTerminalStore.getState().tabs);
      expect([tab?.cwd, tab?.provider]).toEqual([website, opens]);
      unmount();
    },
  );

  it('offers one with Codex where that is all the account has', async () => {
    const view = codexAlone(sampleInstance('work'));
    const { user, container, unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    await user.click(await screen.findByRole('button', { name: '新增 Codex 對話' }));
    await waitFor(() =>
      expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
        { slot: 1, kind: 'claude', provider: 'codex' },
      ]),
    );
    expect(container).not.toHaveTextContent('Claude');
    unmount();
  });

  it('says a stopped account starts with its first conversation', async () => {
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={sampleInstance('research')} />);
    expect(await screen.findByText('開啟對話時會自動啟動')).toBeInTheDocument();
    unmount();
  });

  it.each([
    ['on one line where both fit, a dot between them', 460, undefined],
    ['on a line of its own where they do not, and no dot leads it', 372, 'note'],
    ['under a first line that wraps where it is too long by itself', 296, 'note place'],
  ])('says so %s', async (_, has, folded) => {
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: Element,
    ) {
      const { style, dataset } = this as HTMLElement;
      const needs = dataset.folded ? 340 : 460;
      return new DOMRect(0, 0, style.width === 'max-content' ? needs : has, 18);
    });
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={sampleInstance('research')} />);
    const line = (await screen.findByText('開啟對話時會自動啟動')).parentElement;
    expect(line?.dataset.folded).toBe(folded);
    unmount();
    vi.restoreAllMocks();
  });

  it('cuts neither short, whatever the width', () => {
    expect(css).toContain('.line[data-folded] > .note::before {\n  content: none;');
    expect(css).toContain('.line[data-folded~="place"] > .folder {\n  display: block;');
    expect(css).not.toMatch(/ellipsis|nowrap/);
  });

  it('needs no shared folder to start one', async () => {
    const view = structuredClone(sampleInstance('research'));
    view.instance.id = '0192f7a0-0001-7000-8000-0000000000ff' as InstanceId;
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    expect(await screen.findByRole('button', { name: '新增 Claude 對話' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '選擇資料夾…' })).toBeInTheDocument();
    unmount();
  });

  it('offers no conversation while the disk is missing, and says which way', async () => {
    const view = idleAccount('work');
    view.status.diskMissing = {
      path: '/Volumes/T7/Claude Manager Linux',
      cause: 'notConnected',
      since: '2026-01-02T03:04:05Z',
    };
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    expect(await screen.findByText('磁碟未連接')).toBeVisible();
    expect(screen.queryByRole('button', { name: '新增 Claude 對話' })).toBeNull();
    unmount();
  });

  it('leads to the progress while the sandbox moves', async () => {
    const view = idleAccount('work');
    view.status.state = {
      kind: 'moving',
      to: '/Volumes/T7/Claude Manager Linux',
      stage: 'copying',
      stages: ['preparing', 'copying', 'verifying', 'switching'],
    };
    const { user, unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    expect(screen.queryByRole('button', { name: '新增 Claude 對話' })).toBeNull();
    await user.click(await screen.findByRole('button', { name: '檢視進度' }));
    expect(await screen.findByRole('dialog', { name: '搬移「Work」的沙箱' })).toBeVisible();
    unmount();
  });
});
