import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { HostCheckProblem, HostControlStatus } from '@/ipc/types';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { McpPage } from './McpPage';

/** Answers `host.status` with `answer`; everything else goes to the mock daemon. */
function answerHostStatus(connection: MockConnection, answer: () => Promise<HostControlStatus>) {
  let calls = 0;
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    if (method !== 'host.status') return call(method as never, params as never);
    calls += 1;
    return answer();
  }) as typeof connection.client.call;
  return { calls: () => calls };
}

/** Answers `method` with `answer`, recording each call's parameters. */
function answerMethod(connection: MockConnection, method: string, answer: () => unknown) {
  const calls: unknown[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (name: string, params: unknown) => {
    if (name !== method) return call(name as never, params as never);
    calls.push(params);
    return answer();
  }) as typeof connection.client.call;
  return calls;
}

const SESSION_LOST: HostControlStatus = {
  available: true,
  screenRecording: null,
  accessibility: null,
  active: [],
  isGuiSessionLost: true,
};

function unknown(checkProblem?: HostCheckProblem): HostControlStatus {
  return {
    available: true,
    screenRecording: null,
    accessibility: null,
    active: [],
    ...(checkProblem ? { checkProblem } : {}),
  };
}

async function hostGroup() {
  return screen.findByRole('region', { name: '控制這台電腦' }, { timeout: 3000 });
}

describe('host control permissions', () => {
  it('says “checking” only while the first answer is on its way', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    answerHostStatus(connection, () => new Promise(() => {}));
    const { unmount } = renderWithProviders(<McpPage />, { connection });
    const group = await hostGroup();
    expect(within(group).getAllByText('檢查中')).toHaveLength(2);
    expect(within(group).queryByText('無法檢查')).toBeNull();
    unmount();
  });

  it('still says “checking” after one failed check, which the daemon does not report', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    const host = answerHostStatus(connection, async () => unknown());
    const { unmount } = renderWithProviders(<McpPage />, { connection });
    const group = await hostGroup();
    await vi.waitFor(() => expect(host.calls()).toBeGreaterThan(0));
    expect(within(group).getAllByText('檢查中')).toHaveLength(2);
    expect(within(group).queryByText('無法檢查')).toBeNull();
    unmount();
  });

  it.each([
    [
      'timedOut',
      'macOS 沒有及時回應權限查詢',
      'Mac 可能正在忙碌，Claude Manager 會自動重試；持續發生時，請重新啟動 Mac。',
    ],
    ['notStarted', '無法啟動權限檢查', '請重新安裝 Claude Manager，恢復檢查權限的元件。'],
    [
      'unreadable',
      '權限檢查回傳了無法辨識的結果',
      'Claude Manager 會自動重試；持續發生時，請更新或重新安裝 Claude Manager。',
    ],
  ] as const)(
    'explains a check that keeps failing (%s) once, for both permissions',
    async (problem, title, hint) => {
      pretendPlatform('mac');
      const connection = createMockConnection({ live: false, latency: 0 });
      answerHostStatus(connection, async () => unknown(problem));
      const { unmount } = renderWithProviders(<McpPage />, { connection });
      const group = await hostGroup();
      expect(await within(group).findAllByText('無法檢查')).toHaveLength(2);
      expect(within(group).queryByText('檢查中')).toBeNull();
      expect(within(group).getByText(title)).toBeVisible();
      expect(within(group).getByText(hint)).toBeVisible();
      expect(within(group).getByRole('button', { name: '重新檢查' })).toBeVisible();
      // Neither permission is known to be off, so there is nothing to open in System Settings.
      expect(within(group).queryByRole('button', { name: '開啟設定' })).toBeNull();
      unmount();
    },
  );

  it('says it can’t check, instead of spinning, when the status can’t be read', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    answerHostStatus(connection, async () => {
      throw new DaemonError(apiError('internal', 'could not answer'));
    });
    const { unmount } = renderWithProviders(<McpPage />, { connection });
    const group = await hostGroup();
    expect(await within(group).findAllByText('無法檢查', {}, { timeout: 4000 })).toHaveLength(2);
    expect(within(group).getByText('無法向背景服務取得權限狀態')).toBeVisible();
    expect(within(group).getByText('Claude Manager 會自動重試。')).toBeVisible();
    unmount();
  });

  it('shows the answer once a check works again, and checks again when asked', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    let isFixed = false;
    const host = answerHostStatus(connection, async () =>
      isFixed
        ? { available: true, screenRecording: true, accessibility: false, active: [] }
        : unknown('timedOut'),
    );
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const group = await hostGroup();
    await within(group).findByText('macOS 沒有及時回應權限查詢');
    const before = host.calls();
    isFixed = true;
    await user.click(within(group).getByRole('button', { name: '重新檢查' }));
    expect(await within(group).findByText('已允許')).toBeVisible();
    expect(host.calls()).toBeGreaterThan(before);
    expect(within(group).getByText('未允許')).toBeVisible();
    expect(within(group).getByRole('button', { name: '開啟設定' })).toBeVisible();
    expect(within(group).queryByText('無法檢查')).toBeNull();
    expect(within(group).queryByText('macOS 沒有及時回應權限查詢')).toBeNull();
    unmount();
  });

  it('asks to restart a background service that outlived the screen session, warning about running accounts', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    answerHostStatus(connection, async () => SESSION_LOST);
    const shutdowns = answerMethod(connection, 'system.shutdown', () => null);
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const group = await hostGroup();
    expect(await within(group).findAllByText('無法檢查')).toHaveLength(2);
    expect(within(group).getByText('這台電腦的畫面工作階段重新開始過')).toBeVisible();
    expect(within(group).getByText('背景服務需要重新啟動才能檢查與控制這台電腦。')).toBeVisible();
    // Checking again can't help; only a new background service can.
    expect(within(group).queryByRole('button', { name: '重新檢查' })).toBeNull();
    expect(within(group).queryByRole('button', { name: '開啟設定' })).toBeNull();

    await user.click(await within(group).findByRole('button', { name: '重新啟動背景服務…' }));
    const dialog = await screen.findByRole('alertdialog', { name: '重新啟動背景服務？' });
    expect(within(dialog).getByText(/3 個執行中的帳號會先停止/)).toBeVisible();
    expect(shutdowns).toHaveLength(0);
    await user.click(within(dialog).getByRole('button', { name: '重新啟動' }));
    await vi.waitFor(() => expect(shutdowns).toEqual([{ force: true }]));
    unmount();
  });

  it('restarts at once when no account runs', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    // Restarting the background service then interrupts nothing.
    await connection.client.call('instance.stopAll', { force: true });
    answerHostStatus(connection, async () => SESSION_LOST);
    const shutdowns = answerMethod(connection, 'system.shutdown', () => null);
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const group = await hostGroup();
    await user.click(await within(group).findByRole('button', { name: '重新啟動背景服務' }));
    await vi.waitFor(() => expect(shutdowns).toEqual([{ force: true }]));
    expect(await screen.findByText('背景服務已重新啟動。')).toBeVisible();
    expect(screen.queryByRole('alertdialog', { name: '重新啟動背景服務？' })).toBeNull();
    unmount();
  });

  it('lets each account turn control of this computer off from its sheet', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    answerHostStatus(connection, async () => ({
      available: true,
      screenRecording: true,
      accessibility: true,
      active: [],
    }));
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const group = await hostGroup();
    expect(await within(group).findAllByText('已允許')).toHaveLength(2);
    expect(within(group).getByText('可以使用的帳號')).toBeVisible();
    await user.click(within(group).getByRole('button', { name: '編輯…' }));
    const sheet = await screen.findByRole('dialog', { name: '控制這台電腦' });
    const work = within(sheet).getByRole('switch', { name: 'Work 可以使用' });
    expect(work).toBeChecked();
    await user.click(work);
    expect(work).not.toBeChecked();
    await user.click(within(sheet).getByRole('button', { name: '完成' }));
    const { servers } = await connection.client.call('mcp.list', null);
    const workAccount = (await connection.client.call('instance.list', null)).find(
      (view) => view.instance.name === 'Work',
    );
    expect(servers.find((server) => server.id === 'builtin:hostctl')?.disabledFor).toEqual([
      workAccount?.instance.id,
    ]);
    unmount();
  });

  it('shows access controls on Windows without macOS permissions, and adds live status while active', async () => {
    pretendPlatform('windows');
    const connection = createMockConnection({ live: false, latency: 0 });
    const accounts = await connection.client.call('instance.list', null);
    const work = accounts.find((view) => view.instance.name === 'Work');
    if (!work) throw new Error('missing the Work account');
    let active: string[] = [];
    const host = answerHostStatus(connection, async () => ({ ...unknown('timedOut'), active }));
    const idle = renderWithProviders(<McpPage />, { connection });
    const idleGroup = await hostGroup();
    await vi.waitFor(() => expect(host.calls()).toBeGreaterThan(0));
    expect(within(idleGroup).getByText('可以使用的帳號')).toBeVisible();
    expect(within(idleGroup).queryByText('螢幕錄製')).toBeNull();
    expect(within(idleGroup).queryByText('Work 正在操作')).toBeNull();
    idle.unmount();

    active = [work.instance.id];
    const { unmount } = renderWithProviders(<McpPage />, { connection });
    const group = await hostGroup();
    expect(await within(group).findByText('Work 正在操作')).toBeVisible();
    expect(within(group).getByRole('button', { name: '全部停止' })).toBeVisible();
    expect(within(group).queryByText('無法檢查')).toBeNull();
    expect(within(group).queryByText('macOS 沒有及時回應權限查詢')).toBeNull();
    unmount();
  });

  it('reads in English', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    answerHostStatus(connection, async () => unknown('notStarted'));
    const { unmount } = renderWithProviders(<McpPage />, { connection, language: 'en' });
    const group = await screen.findByRole(
      'region',
      { name: 'Control of This Computer' },
      { timeout: 3000 },
    );
    expect(await within(group).findAllByText('Can’t check')).toHaveLength(2);
    expect(within(group).getByText('The permission check couldn’t start')).toBeVisible();
    unmount();
  });

  it('explains a lost screen session in English', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    answerHostStatus(connection, async () => SESSION_LOST);
    const { unmount } = renderWithProviders(<McpPage />, { connection, language: 'en' });
    const group = await screen.findByRole(
      'region',
      { name: 'Control of This Computer' },
      { timeout: 3000 },
    );
    expect(
      await within(group).findByText('This computer’s screen session restarted'),
    ).toBeVisible();
    expect(
      within(group).getByRole('button', { name: 'Restart background service…' }),
    ).toBeVisible();
    unmount();
  });
});
