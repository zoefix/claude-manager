import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { CrewProject } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../../lineup/testKit';
import { ProjectSheet } from '../ProjectSheet';

function Live() {
  const project = useSampleProject();
  return project ? <ProjectSheet project={project} isOpen onOpenChange={() => {}} /> : null;
}

async function open({ showOps = false } = {}) {
  const { connection, call } = crewMock();
  if (showOps) latestMockCrew()?.showOps();
  const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
  await screen.findByRole('dialog', { name: '專案設定' });
  const rows = () => screen.getByRole('region', { name: '交件、權限、機器與儀表板' });
  const row = (name: RegExp) => within(rows()).getByRole('button', { name });
  const project = async () =>
    (await connection.client.call('crew.projects', null)).find(
      (each) => each.id === crewIds.app,
    ) as CrewProject;
  return { ...view, connection, call, rows, row, project };
}

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

describe('交件、權限、機器與儀表板', () => {
  it('says what is set on each row', async () => {
    const view = await open({ showOps: true });
    expect(view.row(/^交件/)).toHaveTextContent('合併時交給你的指令');
    expect(view.row(/^成員可自己跑的指令/)).toHaveTextContent('2 條');
    expect(view.row(/^工作樹/)).toHaveTextContent('備用 1 個 · 合併後清掉');
    expect(view.row(/^機器狀態指令/)).toHaveTextContent('已設定');
    view.unmount();
  });

  it('warns what members can change before the hand-in is saved', async () => {
    const view = await open();
    await view.user.click(view.row(/^交件/));
    const sheet = await screen.findByRole('dialog', { name: '交件' });
    expect(sheet).toHaveTextContent('會用你的身分在這台電腦上執行');
    expect(sheet).toHaveTextContent('git hooks、git 設定和腳本，帳號的沙箱改得到');
    const command = within(sheet).getByRole('textbox', { name: '交件指令' });
    await view.user.type(command, 'scripts/submit.sh');
    expect(within(sheet).getByRole('list', { name: '這個指令的風險' })).toHaveTextContent(
      '「scripts/submit.sh」在成員改得到的',
    );
    await view.user.click(within(sheet).getByRole('button', { name: '儲存' }));
    await waitFor(async () =>
      expect((await view.project()).handIn).toEqual({ command: 'scripts/submit.sh' }),
    );
    await waitFor(() => expect(view.row(/^交件/)).toHaveTextContent('合併時交給你的指令'));
    view.unmount();
  });

  it('adds a member command, and refuses one that looks like a secret', async () => {
    const view = await open();
    await view.user.click(view.row(/^成員可自己跑的指令/));
    const sheet = await screen.findByRole('dialog', { name: '成員可自己跑的指令' });
    const field = within(sheet).getByRole('textbox', { name: '加入指令' });
    await view.user.type(field, 'gh pr create{Enter}');
    await waitFor(async () =>
      expect((await view.project()).memberCommands).toEqual(['gh pr create']),
    );
    await view.user.type(field, 'login --password=hunter2');
    expect(sheet).toHaveTextContent('看起來像密碼或金鑰');
    expect(within(sheet).getByRole('button', { name: '加入' })).toBeDisabled();
    await view.user.clear(field);
    await view.user.click(within(sheet).getByRole('button', { name: '移除「gh pr create」' }));
    await waitFor(async () => expect((await view.project()).memberCommands).toEqual([]));
    view.unmount();
  });

  it('lets members read a folder, and says why one cannot be read', async () => {
    const view = await open();
    const docs = '/Users/me/Developer/claude-manager/docs';
    expect(view.row(/^成員可只讀的資料夾/)).toHaveTextContent('沒有');
    await view.user.click(view.row(/^成員可只讀的資料夾/));
    const sheet = await screen.findByRole('dialog', { name: '成員可只讀的資料夾' });
    expect(sheet).toHaveTextContent('不是沙箱');
    const field = within(sheet).getByRole('textbox', { name: '加入資料夾' });
    await view.user.type(field, 'docs');
    expect(sheet).toHaveTextContent('請填完整路徑。');
    expect(within(sheet).getByRole('button', { name: '加入' })).toBeDisabled();
    await view.user.clear(field);
    await view.user.type(field, '/Users/me/Developer/claude-manager/../keys');
    expect(sheet).toHaveTextContent('路徑裡不能有「..」。');
    await view.user.clear(field);
    await view.user.type(field, '/Users/me/Private{Enter}');
    expect(
      await within(sheet).findByText('只能是專案資料夾或共用資料夾裡的資料夾。'),
    ).toBeInTheDocument();
    expect(field).toHaveValue('/Users/me/Private');
    await view.user.clear(field);
    await view.user.type(field, `${docs}/{Enter}`);
    await waitFor(async () => expect((await view.project()).memberReadFolders).toEqual([docs]));
    expect(field).toHaveValue('');
    await view.user.type(field, docs);
    expect(sheet).toHaveTextContent('清單裡已經有了。');
    await view.user.clear(field);
    await view.user.click(within(sheet).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(view.row(/^成員可只讀的資料夾/)).toHaveTextContent('1 個'));
    view.unmount();
  });

  it('adds a folder picked on the computer, and removes one', async () => {
    const view = await open();
    const docs = '/Users/me/Developer/claude-manager/docs';
    const design = '/Users/me/Developer/claude-manager/design';
    vi.spyOn(view.connection.host, 'pickFolder').mockResolvedValue(design);
    await view.user.click(view.row(/^成員可只讀的資料夾/));
    const sheet = await screen.findByRole('dialog', { name: '成員可只讀的資料夾' });
    expect(sheet).toHaveTextContent('還沒有資料夾。');
    const field = within(sheet).getByRole('textbox', { name: '加入資料夾' });
    await view.user.type(field, `${docs}{Enter}`);
    await waitFor(async () => expect((await view.project()).memberReadFolders).toEqual([docs]));
    await view.user.click(within(sheet).getByRole('button', { name: '選擇資料夾…' }));
    await waitFor(async () =>
      expect((await view.project()).memberReadFolders).toEqual([docs, design]),
    );
    const list = within(sheet).getByRole('list', { name: '成員可只讀的資料夾' });
    expect(list).toHaveTextContent('~/Developer/claude-manager/design');
    await view.user.click(
      within(list).getByRole('button', { name: '移除「~/Developer/claude-manager/docs」' }),
    );
    await waitFor(async () => expect((await view.project()).memberReadFolders).toEqual([design]));
    view.unmount();
  });

  it('keeps worktree settings, and asks before removing unmerged work', async () => {
    const view = await open({ showOps: true });
    await view.user.click(view.row(/^工作樹/));
    const sheet = await screen.findByRole('dialog', { name: '工作樹' });
    await view.user.click(within(sheet).getByRole('switch', { name: '合併後自動清掉' }));
    await waitFor(async () => expect((await view.project()).keepMergedWorktrees).toBe(true));
    const list = await within(sheet).findByRole('list', { name: '全部工作樹' });
    await view.user.click(within(list).getByRole('button', { name: '移除「cm-old-search」' }));
    const ask = await screen.findByRole('alertdialog', { name: '移除這個工作樹？' });
    expect(ask).toHaveTextContent('還沒合併');
    await view.user.click(within(ask).getByRole('button', { name: '仍要移除' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.removeWorktree', {
        project: crewIds.app,
        path: expect.stringMatching(/cm-old-search$/),
        unmerged: true,
      }),
    );
    await waitFor(() => expect(within(list).queryByText('cm-old-search')).toBeNull());
    view.unmount();
  });

  it('clears closed tasks’ worktrees after asking, and says what stayed', async () => {
    const view = await open({ showOps: true });
    const client = view.connection.client;
    await client.call('crew.handIn', { task: 'th0001', step: 'mark_merged' });
    const { items } = await client.call('crew.worktrees', { project: crewIds.app });
    const merged = items.filter((item) => item.state === 'merged').length;
    expect(merged).toBeGreaterThan(0);
    await view.user.click(view.row(/^工作樹/));
    const sheet = await screen.findByRole('dialog', { name: '工作樹' });
    await view.user.click(within(sheet).getByRole('button', { name: '清掉…' }));
    const ask = await screen.findByRole('alertdialog', { name: '清掉已關閉任務的工作樹？' });
    expect(ask).toHaveTextContent('特意保留的');
    await view.user.click(within(ask).getByRole('button', { name: '清掉' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.clearClosedWorktrees', {
        project: crewIds.app,
      }),
    );
    expect(
      await within(sheet).findByText(new RegExp(`^已移除 ${merged} 個工作樹。`)),
    ).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    view.unmount();
  });

  it('says that a worktree stayed when the daemon would not remove it', async () => {
    const view = await open({ showOps: true });
    await view.user.click(view.row(/^工作樹/));
    const sheet = await screen.findByRole('dialog', { name: '工作樹' });
    const list = await within(sheet).findByRole('list', { name: '全部工作樹' });
    await view.user.click(within(list).getByRole('button', { name: '移除「cm-old-search」' }));
    const ask = await screen.findByRole('alertdialog', { name: '移除這個工作樹？' });
    const said = 'it could not be removed: it has changes that are not committed; it stays';
    view.call.mockRejectedValueOnce(
      new DaemonError(apiError('invalid_request', said, { reason: 'not_now' })),
    );
    await view.user.click(within(ask).getByRole('button', { name: '仍要移除' }));
    expect(await within(ask).findByRole('alert')).toHaveTextContent('資料夾還留著');
    view.unmount();
  });
});
