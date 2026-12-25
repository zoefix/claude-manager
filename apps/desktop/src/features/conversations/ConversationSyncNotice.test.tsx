import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ConversationSyncNotice } from './ConversationSyncNotice';

async function untold({ onboardingDone = true } = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('prefs.update', {
    conversationSyncIntroduced: false,
    onboardingDone,
  });
  return connection;
}

describe('the one-time word on conversation sync', () => {
  it('says it once, then remembers it was said', async () => {
    pretendPlatform('mac');
    const connection = await untold();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<ConversationSyncNotice />, { connection });
    const dialog = await screen.findByRole('dialog', { name: '對話現在會跟著你走' });
    expect(within(dialog).getAllByRole('listitem')).toHaveLength(3);
    expect(
      within(dialog).getByText(/已預設開啟：.+各帳號和這台 Mac 上的 Claude Code 共用/),
    ).toBeVisible();
    expect(within(dialog).getByText(/設定 › 對話/)).toBeVisible();
    const done = within(dialog).getByRole('button', { name: '知道了' });
    expect(done).toHaveFocus();
    await user.click(done);
    expect(call).toHaveBeenCalledWith('prefs.update', { conversationSyncIntroduced: true });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect((await connection.client.call('prefs.get', null)).conversationSyncIntroduced).toBe(true);
    unmount();
  });

  it('takes the person to 設定 › 對話 when asked, and counts that as told too', async () => {
    const connection = await untold();
    const { user, router, unmount } = renderWithProviders(<ConversationSyncNotice />, {
      connection,
    });
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: '前往設定' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/settings/conversations'));
    expect((await connection.client.call('prefs.get', null)).conversationSyncIntroduced).toBe(true);
    unmount();
  });

  it.each([
    ['waits for the first-run flow to finish', { onboardingDone: false, told: false }],
    ['never comes back once told', { onboardingDone: true, told: true }],
  ])('%s', async (_name, { onboardingDone, told }) => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('prefs.update', {
      conversationSyncIntroduced: told,
      onboardingDone,
    });
    const { queryClient, unmount } = renderWithProviders(<ConversationSyncNotice />, {
      connection,
    });
    await waitFor(() =>
      expect(queryClient.getQueryData(queryKeys.preferences)).toMatchObject({ onboardingDone }),
    );
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    unmount();
  });

  it('speaks of this PC on Windows', async () => {
    pretendPlatform('windows');
    const connection = await untold();
    const { unmount } = renderWithProviders(<ConversationSyncNotice />, { connection });
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/這台電腦上的 Claude Code/)).toBeVisible();
    expect(dialog.textContent).not.toContain('Mac');
    unmount();
  });
});
