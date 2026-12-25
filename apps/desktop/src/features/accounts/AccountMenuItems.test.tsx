import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { forgetFolderPrefs, readFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { noteFolder } from '@/features/workspace/currentFolder';
import { createMockConnection } from '@/ipc/mock';
import type { InstanceView } from '@/ipc/types';
import { codexAlone, codexBeside, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountRow } from './AccountRow';

const WEBSITE = '/Users/me/Developer/website';

let leave = () => {};
afterEach(() => {
  leave();
  leave = () => {};
  useTerminalStore.getState().closeAll();
  forgetFolderPrefs();
});

async function openMenu(view: InstanceView) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const copied = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
  const { user, unmount, router } = renderWithProviders(<AccountRow view={view} />, { connection });
  leave = unmount;
  await user.click(await screen.findByRole('button', { name: 'Work 的動作' }));
  const menu = within(await screen.findByRole('menu', { name: 'Work 的動作' }));
  const names = menu.getAllByRole('menuitem').map((item) => item.textContent);
  return { user, menu, names, router, copied };
}

const tabs = () => Object.values(useTerminalStore.getState().tabs);

describe('the menu of an account', () => {
  const view = sampleInstance('work');
  // One that no company looks after, whose item for the desktop app is the name alone.
  const claude = { ...view, status: { ...view.status, monitored: undefined } };

  it.each([
    ['Claude alone', claude, ['開啟桌面版', '新增 Claude 對話']],
    ['both', codexBeside(claude), ['開啟桌面版', '新增 Claude 對話', '新增 Codex 對話']],
    ['Codex alone', codexAlone(claude), ['新增 Codex 對話']],
  ])('offers what its agents have, with %s', async (_, view, offered) => {
    const { names } = await openMenu(view);
    const about = names.filter((name) => /Claude|Codex|桌面版/.test(name ?? ''));
    expect(about).toEqual(offered);
    expect(names).toEqual(expect.arrayContaining(['啟動', '停止', '重新啟動', '設定…']));
  });

  it.each([
    ['Claude alone', claude, ['複製指令']],
    ['both', codexBeside(claude), ['複製 claude1', '複製 codex1']],
    ['Codex alone', codexAlone(claude), ['複製指令']],
  ])('copies the command of each agent, with %s', async (_, view, offered) => {
    const { names } = await openMenu(view);
    expect(names.filter((name) => name?.startsWith('複製'))).toEqual(offered);
  });

  it('copies the command that was picked, and says which', async () => {
    const { user, menu, copied } = await openMenu(codexBeside(claude));
    await user.click(menu.getByRole('menuitem', { name: '複製 codex1' }));
    expect(await screen.findByText('已複製 codex1')).toBeInTheDocument();
    expect(copied.mock.calls).toEqual([['codex1']]);
  });

  it('starts one with Codex in the folder at hand, which keeps the choice', async () => {
    noteFolder(claude.instance.slot, WEBSITE);
    const { user, menu, router } = await openMenu(codexBeside(claude));
    await user.click(menu.getByRole('menuitem', { name: '新增 Codex 對話' }));
    await waitFor(() =>
      expect(tabs()).toMatchObject([{ slot: 1, kind: 'claude', cwd: WEBSITE, provider: 'codex' }]),
    );
    expect(readFolderPrefs(claude.instance.id, WEBSITE).provider).toBe('codex');
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/1'));
  });

  it('starts one with Claude as it always did', async () => {
    noteFolder(claude.instance.slot, WEBSITE);
    const { user, menu } = await openMenu(claude);
    await user.click(menu.getByRole('menuitem', { name: '新增 Claude 對話' }));
    await waitFor(() => expect(tabs()).toMatchObject([{ slot: 1, kind: 'claude', cwd: WEBSITE }]));
    expect(tabs()[0]).not.toHaveProperty('provider');
    expect(readFolderPrefs(claude.instance.id, WEBSITE).provider).toBeUndefined();
  });
});
