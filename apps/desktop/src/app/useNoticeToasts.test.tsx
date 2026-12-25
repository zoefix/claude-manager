import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import type { LinkedWindowInfo } from '@/ipc/client';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewTask, DaemonEvent, Notice } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useNoticeToasts } from './useNoticeToasts';

function Listener() {
  useNoticeToasts();
  return null;
}

async function renderListener(
  connection = createMockConnection({ live: false, latency: 0 }),
  linked: LinkedWindowInfo | null = null,
) {
  const view = renderWithProviders(
    <LinkedWindowProvider value={linked}>
      <Listener />
    </LinkedWindowProvider>,
    { connection, path: '/accounts' },
  );
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  return view;
}

async function findToast(title: string) {
  const toasts = await screen.findByRole('region', { name: /通知|Notifications/ });
  const toast = (await within(toasts).findByText(title)).closest('[role="alertdialog"]');
  if (!(toast instanceof HTMLElement)) throw new Error('no toast');
  return within(toast);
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
  return (event: DaemonEvent) => {
    for (const listener of listeners) listener(event);
  };
}

afterEach(() => toastQueue.clear());

describe('an account stopped because nobody is signed in', () => {
  it('says it stopped and why, with nothing to press', async () => {
    const { connection, unmount } = await renderListener();
    connection.scenarios.endAccess(1, 'auth_required');
    const toast = await findToast('Work 已停止');
    expect(toast.getByText('請先登入')).toBeInTheDocument();
    expect(toast.queryByRole('button', { name: /升級|續費/ })).toBeNull();
    unmount();
  });
});

describe('a copy of a company seat found out while it runs', () => {
  it('says it stopped, why, and to ask the company, with nothing to press', async () => {
    const { connection, unmount } = await renderListener();
    act(() => connection.scenarios.copyBlocked(1, true));
    const toast = await findToast('Work 已停止');
    expect(
      toast.getByText(
        '這個帳號登入的是公司管理的 Claude 帳號。公司不允許匯出、匯入或在這裡使用這類帳號的副本。如有需要，請洽詢公司。',
      ),
    ).toBeInTheDocument();
    // Only the toast's own dismiss: there is no fix to offer.
    expect(toast.getAllByRole('button').map((button) => button.getAttribute('aria-label'))).toEqual(
      ['關閉'],
    );
    unmount();
  });
});

describe('an account left idle', () => {
  it('says it stopped and after how long', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    act(() =>
      send({
        event: 'notice',
        data: { code: 'idle_stopped', instance: ids.work, params: { minutes: '45' } },
      }),
    );
    await findToast('Work 閒置 45 分鐘，已自動停止');
    unmount();
  });

  it('ignores a notice about an account it doesn’t know', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    act(() =>
      send({
        event: 'notice',
        data: { code: 'idle_stopped', instance: 'missing', params: { minutes: '45' } },
      }),
    );
    expect(screen.queryByText(/閒置/)).toBeNull();
    unmount();
  });
});

describe('協作’s notices', () => {
  const goal = { project: 'p1', goal: 'o1', title: '登入頁' };
  const NOTICES: [title: string, notice: Notice][] = [
    [
      '「登入頁」的駕駛員額度快用完了',
      {
        code: 'crew_lead_nearly_full',
        instance: ids.work,
        params: { ...goal, name: 'Work', window: 'weekly', percent: '91' },
      },
    ],
    [
      'Work 的每週額度快滿了',
      {
        code: 'crew_quota_nearly_full',
        instance: ids.work,
        params: { name: 'Work', window: 'weekly', percent: '92' },
      },
    ],
    [
      '「登入頁」的問題快到期限了',
      { code: 'crew_ask_due', instance: null, params: { ...goal, stage: 'soon' } },
    ],
    [
      '前端在「登入頁」的終端機等你 10 分鐘了',
      {
        code: 'crew_terminal_waits',
        instance: null,
        params: { ...goal, task: 't1', member: '前端', minutes: '10' },
      },
    ],
  ];

  it('are left to the notice window', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    act(() => {
      for (const [, data] of NOTICES) send({ event: 'notice', data });
    });
    expect(toastQueue.visibleToasts).toHaveLength(0);
    unmount();
  });

  // The notice window tells of this computer only.
  it.each(NOTICES)('are said in a linked window: %s', async (title, data) => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection, mockLinkedWindow('Ada'));
    act(() => send({ event: 'notice', data }));
    await findToast(title);
    unmount();
  });

  it('say conversation where who does the task has no terminal', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { queryClient, unmount } = await renderListener(connection, mockLinkedWindow('Ada'));
    const task = { id: 't1', worker: { codex: ids.work } } as CrewTask;
    queryClient.setQueryData(queryKeys.crewOpenTasks(goal.project), [task]);
    const params = { ...goal, task: task.id, member: '前端', minutes: '10', kind: 'permission' };
    act(() =>
      send({ event: 'notice', data: { code: 'crew_terminal_waits', instance: null, params } }),
    );
    const toast = await findToast('前端在「登入頁」的對話裡等你 10 分鐘了');
    expect(toast.getByText('等你在對話裡授權')).toBeInTheDocument();
    unmount();
  });
});
