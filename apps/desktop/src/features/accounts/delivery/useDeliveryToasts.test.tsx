import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { DaemonEvent, DeliveryUpdate, InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { DeliveryProgress } from './DeliveryProgress';
import { deliveryName } from './deliveryName';
import { useDeliveryToasts } from './useDeliveryToasts';

function Listener() {
  useDeliveryToasts();
  return (
    <ul aria-label="incoming">
      <DeliveryProgress />
    </ul>
  );
}

/** Lets a test send an event to the app as if the background service had sent it. */
function eventFeed(connection: MockConnection) {
  const listeners = new Set<(event: DaemonEvent) => void>();
  const subscribe = connection.client.subscribe;
  connection.client.subscribe = (listener) => {
    listeners.add(listener);
    const stop = subscribe(listener);
    return () => {
      listeners.delete(listener);
      stop();
    };
  };
  return (update: DeliveryUpdate) =>
    act(() => {
      for (const listener of listeners) listener({ event: 'delivery.changed', data: update });
    });
}

async function renderListener(connection = createMockConnection({ live: false, latency: 0 })) {
  const view = renderWithProviders(<Listener />, { connection, path: '/accounts' });
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  return view;
}

async function findToast(title: string) {
  const toasts = await screen.findByRole('region', { name: /通知|Notifications/ });
  const toast = (await within(toasts).findByText(title)).closest('[role="alertdialog"]');
  if (!(toast instanceof HTMLElement)) throw new Error('no toast');
  return within(toast);
}

afterEach(() => toastQueue.clear());

describe('an account the company delivers', () => {
  it('says once it is in, and opens it', async () => {
    const { connection, router, user, unmount } = await renderListener();
    connection.scenarios.deliverAccount();

    const toast = await findToast('公司交付的帳號「Acme Support」已匯入');
    expect(toast.getByText('終端機指令是 claude5')).toBeInTheDocument();
    await user.click(toast.getByRole('button', { name: '開啟' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/5'));
    // Nothing is left on its way in.
    expect(screen.queryByRole('progressbar')).toBeNull();
    unmount();
  });

  it('names the command of each agent it came with', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { queryClient, unmount } = await renderListener(connection);
    const { instance, status } = sampleInstance('personal');
    act(() => {
      queryClient.setQueryData<InstanceView[]>(queryKeys.instances, [
        { instance: { ...instance, hasCodex: true }, status },
      ]);
    });
    send({
      id: 'd3',
      fileName: 'Personal.cmaccount',
      state: 'imported',
      instance: instance.id,
      accountName: 'Personal',
    });
    const toast = await findToast('公司交付的帳號「Personal」已匯入');
    expect(toast.getByText('終端機指令是 claude2、codex2')).toBeInTheDocument();
    unmount();
  });

  it('says why it could not be imported, with no retry but the fix that helps', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const openSettings = vi.spyOn(connection.host, 'openSystemSettings');
    const { user, unmount } = await renderListener(connection);
    connection.scenarios.failDelivery();

    const toast = await findToast('無法匯入公司交付的帳號「Acme Research 2026-11-16」');
    expect(toast.getByText('磁碟可用空間不足。稍後會自動再試。')).toBeInTheDocument();
    expect(toast.queryByRole('button', { name: /重試/ })).toBeNull();
    await user.click(toast.getByRole('button', { name: '打開儲存空間設定' }));
    expect(openSettings).toHaveBeenCalledWith('storage');
    unmount();
  });

  it('tells the same failure of the same copy only once', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    const failure: DeliveryUpdate = {
      id: 'd1',
      fileName: '',
      state: 'failed',
      error: { code: 'download_failed', message: 'reset' },
    };

    send(failure);
    await findToast('無法匯入公司交付的帳號');
    toastQueue.clear();
    send(failure);
    send({ ...failure, state: 'downloading', error: undefined, percent: 10 });
    await waitFor(() => expect(screen.getByRole('progressbar')).toBeInTheDocument());
    expect(screen.queryByText('無法匯入公司交付的帳號')).toBeNull();
    unmount();
  });

  it('shows a quiet row while it downloads, then while it imports', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    const base = { id: 'd2', fileName: 'Work 2026-11-16.cmaccount' };

    send({ ...base, state: 'downloading', percent: 42 });
    const row = await screen.findByRole('progressbar', {
      name: '正在下載公司交付的帳號「Work 2026-11-16」',
    });
    expect(row).toHaveAttribute('aria-valuenow', '42');
    expect(row).toHaveTextContent('Work 2026-11-16');
    expect(row).toHaveTextContent('42%');

    send({ ...base, state: 'importing' });
    const importing = await screen.findByRole('progressbar', {
      name: '正在匯入公司交付的帳號「Work 2026-11-16」',
    });
    expect(importing).not.toHaveAttribute('aria-valuenow');
    expect(importing).toHaveTextContent('匯入中');

    send({ ...base, state: 'failed', error: { code: 'internal', message: 'x' } });
    await waitFor(() => expect(screen.queryByRole('progressbar')).toBeNull());
    unmount();
  });
});

describe('the name of a delivered copy', () => {
  it('is its file name without the extension, on one short line', () => {
    expect(deliveryName('Work 2026-11-16.cmaccount')).toBe('Work 2026-11-16');
    expect(deliveryName('  Team\u0007\nA.CMACCOUNT ')).toBe('Team A');
    expect(deliveryName('.cmaccount')).toBeNull();
    expect(deliveryName('x'.repeat(80))).toBe(`${'x'.repeat(59)}…`);
  });
});
