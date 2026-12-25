import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ConversationsSettings } from './ConversationsSettings';

/** The mock with Work (slot 1) and Personal (slot 2) running, Client A starting, Research off. */
function connected() {
  return createMockConnection({ live: false, latency: 0 });
}

describe('conversation settings', () => {
  it('offers one switch for everyone, then each account with how its sync is doing', async () => {
    pretendPlatform('mac');
    const { user, connection, unmount } = renderWithProviders(<ConversationsSettings />);
    const forAll = await screen.findByRole('switch', { name: '同步對話' });
    await waitFor(() => expect(forAll).toBeChecked());
    expect(
      screen.getByText(
        '共用資料夾裡和 Claude 的對話只有一份，所有帳號和這台 Mac 上的 Claude Code 都能接著聊。',
      ),
    ).toBeVisible();

    const accounts = await screen.findByRole('region', { name: '帳號' });
    expect(within(accounts).getAllByRole('switch')).toHaveLength(4);
    const work = within(accounts).getByRole('switch', { name: '同步 Work 的對話' });
    expect(work).toBeChecked();
    expect(
      within(accounts).getByRole('switch', { name: '同步 Research 的對話' }),
    ).not.toBeChecked();
    expect(await within(accounts).findByText('同步中 · 看得到 4 個專案')).toBeVisible();
    expect(within(accounts).getByText('同步中 · 看得到 3 個專案')).toBeVisible();
    expect(within(accounts).getByText('啟動中')).toBeVisible();
    expect(within(accounts).getByText('只用自己沙箱裡的對話')).toBeVisible();
    expect(work).toHaveAccessibleDescription('同步中 · 看得到 4 個專案');
    expect(
      within(accounts).getByText(
        '帳號只看得到它能使用的共用資料夾裡的對話，其他地方的對話留在原處。帳號也刪不掉這台 Mac 上的對話紀錄。',
      ),
    ).toBeVisible();
    // The retired pool between accounts, and handing everything to the Mac, are gone.
    expect(screen.queryByText(/與其他帳號共用/)).toBeNull();
    expect(screen.getAllByRole('switch')).toHaveLength(5);
    expect(screen.queryByText('詳細資訊')).toBeNull();

    const call = vi.spyOn(connection.client, 'call');
    await user.click(within(accounts).getByRole('switch', { name: '同步 Research 的對話' }));
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { syncHostSessions: true },
    });
    // Research's Linux is off, so it syncs once it starts.
    expect(await within(accounts).findByText('已停止')).toBeVisible();
    unmount();
  });

  it('leaves out an account with Codex alone, whose conversations are always its own', async () => {
    const connection = connected();
    connection.scenarios.codex.takeClaudeOut(2);
    const { unmount } = renderWithProviders(<ConversationsSettings />, { connection });
    const accounts = await screen.findByRole('region', { name: '帳號' });
    expect(within(accounts).getAllByRole('switch')).toHaveLength(3);
    expect(within(accounts).queryByRole('switch', { name: '同步 Personal 的對話' })).toBeNull();
    unmount();
  });

  it('holds every account back while sync is off for everyone, keeping their own choices', async () => {
    pretendPlatform('mac');
    const { user, connection, unmount } = renderWithProviders(<ConversationsSettings />);
    const call = vi.spyOn(connection.client, 'call');
    const forAll = await screen.findByRole('switch', { name: '同步對話' });
    await waitFor(() => expect(forAll).toBeEnabled());
    const accounts = await screen.findByRole('region', { name: '帳號' });
    await user.click(forAll);

    expect(call).toHaveBeenCalledWith('prefs.update', { conversationSync: false });
    await waitFor(() => expect(within(accounts).getAllByText('同步對話已關閉')).toHaveLength(4));
    for (const control of within(accounts).getAllByRole('switch')) expect(control).toBeDisabled();
    expect(within(accounts).getByRole('switch', { name: '同步 Work 的對話' })).toBeChecked();
    expect((await connection.client.call('prefs.get', null)).conversationSync).toBe(false);
    const work = await connection.client.call('instance.get', { instance: ids.work });
    expect(work.instance.syncHostSessions).toBe(true);
    unmount();
  });

  it('says why sync failed in plain words, with the daemon’s own under details', async () => {
    pretendPlatform('mac');
    const connection = connected();
    connection.scenarios.conversationSyncProblem(2, 'notMounted');
    const { user, unmount } = renderWithProviders(<ConversationsSettings />, { connection });
    const accounts = await screen.findByRole('region', { name: '帳號' });
    expect(await within(accounts).findByText('無法同步 · 暫時只用自己的對話')).toBeVisible();
    const reason =
      '這個帳號的沙箱還沒接上共用的對話，會自動繼續嘗試。一直接不上，就重新啟動這個帳號。';
    expect(within(accounts).getByText(reason)).toBeVisible();
    const personal = within(accounts).getByRole('switch', { name: '同步 Personal 的對話' });
    expect(personal).toBeChecked();
    expect(personal).toHaveAccessibleDescription(`無法同步 · 暫時只用自己的對話 ${reason}`);
    // Only the account with a problem has anything more to say.
    expect(within(accounts).getAllByText('詳細資訊')).toHaveLength(1);

    await user.click(within(accounts).getByRole('button', { name: '詳細資訊' }));
    expect(
      await within(accounts).findByText(/cm: shared folder conversations is not available$/),
    ).toBeVisible();

    connection.scenarios.conversationSyncProblem(2, null);
    expect(
      await within(accounts).findByText('同步中 · 看得到 3 個專案', undefined, { timeout: 6000 }),
    ).toBeVisible();
    expect(within(accounts).queryByText(reason)).toBeNull();
    unmount();
  }, 10_000);

  it('keeps syncing while some earlier conversations are still to move in', async () => {
    pretendPlatform('mac');
    const connection = connected();
    connection.scenarios.conversationSyncProblem(1, 'migrationIncomplete');
    const { unmount } = renderWithProviders(<ConversationsSettings />, { connection });
    const accounts = await screen.findByRole('region', { name: '帳號' });
    expect(await within(accounts).findByText('同步中 · 看得到 4 個專案')).toBeVisible();
    expect(
      within(accounts).getByText(
        '這個帳號沙箱裡原有的部分對話還沒搬進共用的對話，下次啟動時會再試。',
      ),
    ).toBeVisible();
    unmount();
  });

  it('shows a stopped account as stopped, and a running one as syncing again', async () => {
    pretendPlatform('mac');
    const connection = connected();
    const { unmount } = renderWithProviders(<ConversationsSettings />, { connection });
    const accounts = await screen.findByRole('region', { name: '帳號' });
    expect(await within(accounts).findByText('同步中 · 看得到 3 個專案')).toBeVisible();
    await connection.client.call('instance.stop', { instance: ids.personal, force: false });
    expect(await within(accounts).findByText('已停止')).toBeVisible();
    unmount();
  });

  it('speaks of this computer on Windows', async () => {
    pretendPlatform('windows');
    const connection = connected();
    connection.scenarios.conversationSyncProblem(1, 'folderUnavailable');
    const { unmount } = renderWithProviders(<ConversationsSettings />, { connection });
    expect(
      await screen.findByText(
        '共用資料夾裡和 Claude 的對話只有一份，所有帳號和這台電腦上的 Claude Code 都能接著聊。',
      ),
    ).toBeVisible();
    const accounts = await screen.findByRole('region', { name: '帳號' });
    expect(within(accounts).getByText(/帳號也刪不掉這台電腦上的對話紀錄/)).toBeVisible();
    expect(
      await within(accounts).findByText('這台電腦上的對話資料夾目前無法使用，恢復後會自動接上。'),
    ).toBeVisible();
    expect(document.body.textContent).not.toContain('Mac');
    unmount();
  });
});
