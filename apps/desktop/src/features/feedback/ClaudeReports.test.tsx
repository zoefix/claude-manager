import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { AboutSettings } from '@/features/settings/sections/AboutSettings';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { ClaudeFeedbackSummary } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { ClaudeReportSheet } from './ClaudeReportSheet';
import { useClaudeReportToasts } from './useClaudeReportToasts';

function Listener() {
  useClaudeReportToasts();
  return null;
}

afterEach(() => toastQueue.clear());

describe('reports Claude sends by itself', () => {
  it('announces each one and opens exactly what was sent', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { user, unmount } = renderWithProviders(<Listener />, { connection });
    await waitFor(() => expect(connection.client.connectionState()).toBe('connected'));
    connection.scenarios.claudeReport(1);

    const region = await screen.findByRole('region', { name: /通知/ });
    const toast = within(region)
      .getByText('已自動送出一份回報')
      .closest('[role="alertdialog"]') as HTMLElement;
    expect(
      within(toast).getByText('Work · 換了代理伺服器之後，帳號的 Chrome 一直回報 ECONNRESET'),
    ).toBeVisible();
    await user.click(within(toast).getByRole('button', { name: '查看內容' }));

    const sheet = await screen.findByRole('dialog', { name: '自動送出的回報' });
    expect(
      await within(sheet).findByText('換了代理伺服器之後，帳號的 Chrome 一直回報 ECONNRESET'),
    ).toBeVisible();
    expect(within(sheet).getByText(/Work 的程式助手在 .+ 直接送出了這份回報/)).toBeVisible();
    expect(within(sheet).getByText('Bug 回饋')).toBeVisible();
    expect(within(sheet).getAllByText('Work · claude1')[0]).toBeVisible();
    expect(within(sheet).getByText(/net::ERR_CONNECTION_RESET/)).toBeVisible();
    expect(within(sheet).getByRole('img', { name: '第 1 張截圖，1,600 × 1,000' })).toBeVisible();
    const files = within(sheet).getByRole('region', { name: '附上的檔案' });
    expect(within(files).getByText('背景服務記錄')).toBeVisible();
    expect(within(files).getByText('沙箱開機訊息')).toBeVisible();
    expect(within(files).getAllByText(/已遮蔽 \d+ 處/).length).toBeGreaterThan(0);
    // Read-only: nothing to change or send again.
    expect(within(sheet).queryByRole('checkbox')).toBeNull();
    expect(within(sheet).queryByRole('textbox')).toBeNull();
    expect(within(sheet).queryByRole('button', { name: '送出' })).toBeNull();
    unmount();
  });

  it('lists them in Diagnostics, newest first, and adds new ones as they arrive', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { user, queryClient, unmount } = renderWithProviders(<AboutSettings />, {
      connection,
      path: '/settings',
    });
    const group = await screen.findByRole('region', { name: '自動送出的回報' });
    expect(within(group).getByText('讓帳號瀏覽器的分頁可以在帳號之間移動')).toBeVisible();
    expect(within(group).getByText(/^Research · .+ · 回報編號 [0-9A-Z]{8}$/)).toBeVisible();

    connection.scenarios.claudeReport(1);
    await waitFor(() =>
      expect(
        queryClient.getQueryData<ClaudeFeedbackSummary[]>(queryKeys.claudeFeedback)?.length,
      ).toBe(2),
    );
    const views = within(group).getAllByRole('button', { name: /^查看「/ });
    expect(views.map((button) => button.getAttribute('aria-label'))).toEqual([
      '查看「換了代理伺服器之後，帳號的 Chrome 一直回報 ECONNRESET」',
      '查看「讓帳號瀏覽器的分頁可以在帳號之間移動」',
    ]);
    await user.click(views[1] as HTMLElement);
    const sheet = await screen.findByRole('dialog', { name: '自動送出的回報' });
    expect(await within(sheet).findByText('沒有附上記錄或診斷資料。')).toBeVisible();
    expect(within(sheet).getByText('功能建議')).toBeVisible();
    unmount();
  });

  it('says so when the kept copy is gone', async () => {
    const { unmount } = renderWithProviders(
      <ClaudeReportSheet isOpen onOpenChange={() => {}} id="missing" />,
    );
    expect(await screen.findByText('這份回報的副本已不在這台電腦上')).toBeVisible();
    unmount();
  });

  it('stays out of Diagnostics until Claude has sent something', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = connection.client.call.bind(connection.client);
    connection.client.call = (async (method: string, params: unknown) =>
      method === 'feedback.claudeList'
        ? []
        : call(method as never, params as never)) as typeof connection.client.call;
    const { queryClient, unmount } = renderWithProviders(<AboutSettings />, {
      connection,
      path: '/settings',
    });
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.claudeFeedback)).toEqual([]));
    expect(screen.queryByRole('region', { name: '自動送出的回報' })).toBeNull();
    unmount();
  });
});
