import { act, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { goThrough } from '@/features/proxies/proxyTestKit';
import type { DaemonClient } from '@/ipc/client';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { AccountArchiveProgress, AccountArchiveSummary, DaemonEvent } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import * as toasts from '@/ui/Toast';
import { CreateAccountArchiveSheet } from './CreateAccountArchiveSheet';
import { ImportAccountArchiveSheet } from './ImportAccountArchiveSheet';

const PASSWORD = 'correct horse battery';
const SUMMARY: AccountArchiveSummary = {
  schema: 2,
  platform: 'macos',
  architecture: 'aarch64',
  createdAt: '2026-10-16T00:00:00Z',
  appVersion: '0.1.0',
  accountId: ids.work,
  name: 'Work',
  slot: 1,
  fileCount: 5,
  logicalBytes: 1024,
  storedBytes: 512,
  includesLinux: true,
  includesBrowser: false,
  conversationScope: 'excluded',
  externalFolders: ['/Users/example/Project'],
};

/** Lets a test send `account.archive.progress` as if the background service had sent it. */
function progressFeed(connection: MockConnection) {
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
  return (data: AccountArchiveProgress) =>
    act(() => {
      for (const listener of listeners) listener({ event: 'account.archive.progress', data });
    });
}

/** Decimal, as the app shows sizes. */
const GB = 1000 ** 3;

describe('account environment archive sheets', () => {
  it('follows an export step by step and cancels it on request', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = progressFeed(connection);
    const original = connection.client.call.bind(connection.client);
    let operation = '';
    let fail: (error: unknown) => void = () => {};
    const cancels = vi.fn();
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.create') {
        operation = (params as { operation: string }).operation;
        return new Promise((_, reject) => {
          fail = reject;
        });
      }
      if (method === 'account.archive.cancel') {
        cancels(params);
        fail(
          new DaemonError({
            code: 'cancelled',
            message: 'account archive operation was cancelled',
          }),
        );
        return Promise.resolve(null);
      }
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const closed = vi.fn();
    const toast = vi.spyOn(toasts, 'showToast');
    const { user, unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={closed} />,
      { connection },
    );
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '匯出帳號…' }));
    const steps = await screen.findByRole('list', { name: '匯出步驟' });
    expect(operation).toMatch(/^[0-9a-f-]{36}$/);
    const stages = [
      'preparing',
      'linuxCopy',
      'linuxCheck',
      'scanning',
      'writing',
      'verifying',
    ] as const;
    send({ operation, stage: 'linuxCopy', stages: [...stages], done: 3.2 * GB, total: 18 * GB });
    const list = await screen.findByRole('list', { name: '匯出步驟' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(6);
    expect(within(list).getByLabelText('準備，已完成')).toBeVisible();
    expect(within(list).getByLabelText('複製沙箱，進行中')).toBeVisible();
    expect(within(list).getByLabelText('最後檢查，尚未開始')).toBeVisible();
    expect(screen.getByText('3.2 GB／18 GB')).toBeVisible();
    expect(screen.getByRole('progressbar', { name: '複製沙箱' })).toHaveAttribute(
      'aria-valuenow',
      String(3.2 * GB),
    );
    send({ operation: 'someone-else', stage: 'writing', stages: [...stages], done: 1, total: 2 });
    expect(within(list).getByLabelText('複製沙箱，進行中')).toBeVisible();
    send({ operation, stage: 'verifying', stages: [...stages], done: 0, total: 0 });
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(steps).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '匯出帳號…' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '關閉' })).not.toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(closed).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '取消匯出' }));
    await waitFor(() => expect(cancels).toHaveBeenCalledWith({ operation }));
    expect(await screen.findByRole('button', { name: '匯出帳號…' })).toBeVisible();
    expect(toast).toHaveBeenCalledWith({ title: '已取消匯出' });
    expect(screen.queryByText('操作已取消')).not.toBeInTheDocument();
    expect(closed).not.toHaveBeenCalled();
    unmount();
    toast.mockRestore();
  });

  it('names the folder and the sizes when the copy does not fit', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.create') {
        return Promise.reject(
          new DaemonError({
            code: 'not_enough_disk',
            message: 'not enough free disk space while writing the archive file',
            params: {
              reason: 'archive_destination',
              needed: String(19 * GB),
              available: String(3.2 * GB),
            },
          }),
        );
      }
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const { user, unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
      { connection },
    );
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '匯出帳號…' }));
    expect(await screen.findByText('存放副本的磁碟空間不足')).toBeVisible();
    expect(
      screen.getByText(
        '副本需要約 19 GB，這個磁碟只剩 3.2 GB。請存到其他磁碟，或清出空間後再匯出一次。',
      ),
    ).toBeVisible();
    unmount();
  });

  it('says how to repair a damaged sandbox disk, with only a way to close', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client);
    let creates = 0;
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.create') {
        creates += 1;
        return Promise.reject(
          new DaemonError({
            code: 'account_archive_unsupported',
            message: 'the Linux file system has errors',
            params: { reason: 'linux_disk_damaged' },
          }),
        );
      }
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const closed = vi.fn();
    const { user, unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={closed} />,
      { connection },
    );
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '匯出帳號…' }));
    const dialog = screen.getByRole('dialog');
    expect(await within(dialog).findByText('這個帳號的沙箱磁碟有錯誤')).toBeVisible();
    expect(within(dialog).getByText(/請先啟動帳號並等它啟動完成/)).toBeVisible();
    expect(dialog).not.toHaveTextContent('無法在這裡搬移這個帳號');
    expect(within(dialog).queryByLabelText('密碼')).toBeNull();
    expect(within(dialog).queryByRole('button', { name: '匯出帳號…' })).toBeNull();
    expect(within(dialog).queryByRole('button', { name: '重試' })).toBeNull();
    const buttons = within(dialog).getAllByRole('button', { name: '關閉' });
    // The header's close button and the footer's, which has the focus.
    expect(buttons).toHaveLength(2);
    await waitFor(() => expect(buttons[1]).toHaveFocus());
    await user.click(buttons[1] as HTMLElement);
    expect(closed).toHaveBeenCalledWith(false);
    expect(creates).toBe(1);
    unmount();
  });

  describe('when the proxy cannot be taken along', () => {
    async function refuse(params: Record<string, string>) {
      const connection = createMockConnection({ live: false, latency: 0 });
      const original = connection.client.call.bind(connection.client);
      connection.client.call = ((method: string, sent: unknown) =>
        method === 'account.archive.create'
          ? Promise.reject(
              new DaemonError({ code: 'keychain_failed', message: 'private details', params }),
            )
          : original(method as never, sent as never)) as DaemonClient['call'];
      const view = renderWithProviders(
        <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
        { connection },
      );
      await view.user.type(await screen.findByLabelText('密碼'), PASSWORD);
      await view.user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
      await view.user.click(screen.getByRole('button', { name: '匯出帳號…' }));
      return view;
    }

    it('asks for it again and leads to what is missing', async () => {
      const { user, unmount } = await refuse({ reason: 'not_stored', proxy: 'Taipei' });
      expect(await screen.findByText('「Taipei」這個代理要重新填一次')).toBeVisible();
      await user.click(screen.getByRole('button', { name: '編輯代理伺服器' }));
      const editor = within(await screen.findByRole('dialog', { name: '編輯「Taipei」' }));
      await waitFor(() => expect(editor.getByLabelText('使用者名稱')).toHaveFocus());
      unmount();
    });

    it('sends to the administrator for one the company manages', async () => {
      const { unmount } = await refuse({ reason: 'not_stored' });
      expect(await screen.findByText('代理要重新填一次')).toBeVisible();
      expect(screen.getByText(/管理員/)).toBeVisible();
      expect(screen.queryByRole('button', { name: '編輯代理伺服器' })).toBeNull();
      unmount();
    });
  });

  it('names the proxies on the way whose passwords the file takes along', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.research} isOpen onOpenChange={vi.fn()} />,
      { connection },
    );
    expect(await screen.findByRole('heading', { name: '匯出「Research」' })).toBeVisible();
    expect(screen.queryByText(/前置代理/)).not.toBeInTheDocument();

    await act(() => goThrough(connection, ids.taipei, ids.tokyo));
    expect(await screen.findByText('會一起帶走前置代理「Tokyo 1」的密碼。')).toBeVisible();
    // Osaka Home has no user name and password, but its link holds a key.
    await act(() => goThrough(connection, ids.tokyo, ids.osaka));
    expect(
      await screen.findByText('會一起帶走前置代理「Osaka Home」、「Tokyo 1」的密碼。'),
    ).toBeVisible();
    await act(async () => {
      await connection.client.call('proxy.update', { id: ids.tokyo, credentials: 'clear' });
    });
    expect(await screen.findByText('會一起帶走前置代理「Osaka Home」的密碼。')).toBeVisible();
    unmount();
  });

  it('does not export with a short password or a mismatching confirmation', async () => {
    const { user, connection, unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
    );
    const destination = vi.spyOn(connection.host, 'chooseAccountArchiveDestination');
    expect(
      await screen.findByText(
        'Google Chrome 的資料在沙箱裡，會隨副本保留；部分網站可能要求重新驗證登入。',
      ),
    ).toBeVisible();
    expect(
      screen.getByText('這是副本，來源帳號與沙箱不會被移除；匯出後仍可繼續使用。'),
    ).toBeVisible();
    await user.type(await screen.findByLabelText('密碼'), 'short');
    await user.type(screen.getByLabelText('再輸入一次'), 'different');
    await user.click(screen.getByRole('button', { name: '匯出帳號…' }));
    expect(await screen.findByText('密碼至少要 12 個字元。')).toBeVisible();
    expect(screen.getByText('兩次輸入的密碼不一樣。')).toBeVisible();
    expect(destination).not.toHaveBeenCalled();
    unmount();
  });

  it('suggests a file named after the account', async () => {
    const { user, connection, unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
    );
    const destination = vi
      .spyOn(connection.host, 'chooseAccountArchiveDestination')
      .mockResolvedValue(null);
    expect(await screen.findByRole('heading', { name: '匯出「Work」' })).toBeVisible();
    await user.type(screen.getByLabelText('密碼'), PASSWORD);
    await user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '匯出帳號…' }));
    await waitFor(() =>
      expect(destination).toHaveBeenCalledWith(
        expect.stringMatching(/^Work \d{4}-\d{2}-\d{2}\.cmaccount$/),
      ),
    );
    unmount();
  });

  it('ignores legacy project references in the preview and import confirmation', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client);
    const imports = vi.fn();
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.inspect') return Promise.resolve(SUMMARY);
      if (method === 'account.archive.import') {
        imports(params);
        return Promise.resolve({
          id: ids.work,
          name: 'Work',
          slot: 5,
          externalFolders: SUMMARY.externalFolders,
        });
      }
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const closed = vi.fn();
    const toast = vi.spyOn(toasts, 'showToast');
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={closed} />,
      { connection },
    );
    expect(await screen.findByText('Google Chrome 的資料在沙箱裡，會隨副本帶過去。')).toBeVisible();
    await user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '繼續' }));
    expect(
      await screen.findByText('保留沙箱裡的軟體與設定，不帶入舊專案關聯與開著的 Claude 對話。'),
    ).toBeVisible();
    expect(screen.queryByText('/Users/example/Project')).not.toBeInTheDocument();
    expect(screen.queryByText('需要另外搬移的資料夾')).not.toBeInTheDocument();
    expect(screen.getByText('macos · aarch64')).toBeVisible();
    expect(screen.getByText('不包含 /resume 對話歷史')).toBeVisible();
    expect(screen.queryByText(/舊版格式/)).not.toBeInTheDocument();
    expect(screen.getByText('已有這個帳號時不會匯入，也不會覆寫')).toBeVisible();
    expect(imports).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '匯入帳號' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(imports).toHaveBeenCalledWith({
      path: '/Users/me/Documents/Claude Manager account.cmaccount',
      password: PASSWORD,
      operation: expect.stringMatching(/^[0-9a-f-]{36}$/),
    });
    expect(toast).toHaveBeenCalledWith(
      expect.objectContaining({
        description: '保留沙箱裡的軟體與設定，不帶入舊專案關聯與開著的 Claude 對話。',
      }),
    );
    expect(screen.queryByText('外部共用資料夾需要另外搬移，再重新共用')).not.toBeInTheDocument();
    unmount();
    toast.mockRestore();
  });

  it('identifies history that may be present in legacy archives', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.inspect')
        return Promise.resolve({ ...SUMMARY, schema: 1, conversationScope: 'guest-disk-only' });
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={vi.fn()} />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '繼續' }));
    expect(await screen.findByText('舊版格式，可能包含沙箱內的 /resume 對話歷史')).toBeVisible();
    expect(screen.queryByText('不包含 /resume 對話歷史')).not.toBeInTheDocument();
    unmount();
  });

  it('promises an independent account for a new copy', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.inspect') return Promise.resolve({ ...SUMMARY, schema: 3 });
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={vi.fn()} />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '繼續' }));
    expect(await screen.findByText('會建立獨立的新帳號；原帳號不受影響。')).toBeVisible();
    expect(screen.queryByText('已有這個帳號時不會匯入，也不會覆寫')).not.toBeInTheDocument();
    unmount();
  });

  it('says Google Chrome’s data goes along inside the sandbox', async () => {
    const exporting = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
    );
    expect(
      await screen.findByText(
        '沙箱與其中的資料（包含 Google Chrome 的登入資料與 Cookie）、代理伺服器設定',
      ),
    ).toBeVisible();
    exporting.unmount();

    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.inspect') return Promise.resolve({ ...SUMMARY, schema: 3 });
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={vi.fn()} />,
      { connection },
    );
    expect(await screen.findByText('Google Chrome 的資料在沙箱裡，會隨副本帶過去。')).toBeVisible();
    await user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '繼續' }));
    expect(await screen.findByText('沙箱磁碟與帳號資料')).toBeVisible();
    // Chrome is in the sandbox, so the preview lists no browser of its own.
    expect(screen.getByRole('dialog')).not.toHaveTextContent('瀏覽器');
    unmount();
  });

  it('explains the retained Linux environment without old project paths in English', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.inspect') return Promise.resolve({ ...SUMMARY, schema: 3 });
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={vi.fn()} />,
      { connection, language: 'en' },
    );
    await user.click(await screen.findByRole('button', { name: 'Choose file…' }));
    await user.type(await screen.findByLabelText('Password'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(
      await screen.findByText(
        'Keeps the sandbox’s software and settings without old project links or open Claude conversations.',
      ),
    ).toBeVisible();
    expect(screen.queryByText('/Users/example/Project')).not.toBeInTheDocument();
    expect(screen.queryByText('Folders to move separately')).not.toBeInTheDocument();
    expect(
      screen.getByText(
        'Creates a separate, independent account. The original account is unchanged.',
      ),
    ).toBeVisible();
    unmount();
  });
});

describe('account environment archive sheets on Windows', () => {
  const WINDOWS_SUMMARY: AccountArchiveSummary = {
    ...SUMMARY,
    schema: 3,
    platform: 'windows',
    architecture: 'x86_64',
  };

  beforeEach(() => pretendPlatform('windows'));

  function inspecting(summary: AccountArchiveSummary) {
    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.inspect') return Promise.resolve(summary);
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    return connection;
  }

  it('says exactly what an export carries and what stays behind', async () => {
    const { unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
    );
    expect(
      await screen.findByText(
        '沙箱與其中的資料（包含 Google Chrome 的登入資料與 Cookie）、代理伺服器設定',
      ),
    ).toBeVisible();
    expect(
      screen.getByText('/resume 對話歷史、舊專案關聯、開著的 Claude 對話、共用資料夾內容'),
    ).toBeVisible();
    expect(
      screen.getByText(
        'Google Chrome 的資料在沙箱裡，會隨副本保留；部分網站可能要求重新驗證登入。',
      ),
    ).toBeVisible();
    expect(
      screen.getByText('這是副本，來源帳號與沙箱不會被移除；匯出後仍可繼續使用。'),
    ).toBeVisible();
    expect(
      screen.getByText('只能匯入 Windows x64 電腦，對方的 App 版本與這台相差 10 版以內即可。'),
    ).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent(/Mac|鑰匙圈|Apple/);
    unmount();
  });

  it('explains the same scope in English', async () => {
    const { unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
      { language: 'en' },
    );
    expect(
      await screen.findByText(
        'Sandbox and its data, Google Chrome’s sign-ins and cookies included; proxy settings',
      ),
    ).toBeVisible();
    expect(
      screen.getByText(
        '/resume history, old project links, open Claude conversations, shared folder contents',
      ),
    ).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent(/\bMac\b|keychain|Apple/i);
    unmount();
  });

  it('previews an independent copy with its data and exclusions', async () => {
    const closed = vi.fn();
    const toast = vi.spyOn(toasts, 'showToast');
    const connection = inspecting(WINDOWS_SUMMARY);
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.import') {
        return Promise.resolve({ id: ids.work, name: 'Work', slot: 5, externalFolders: [] });
      }
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={closed} />,
      { connection },
    );
    expect(await screen.findByText('Google Chrome 的資料在沙箱裡，會隨副本帶過去。')).toBeVisible();
    expect(
      screen.getByText('只能匯入 Windows x64 電腦，對方的 App 版本與這台相差 10 版以內即可。'),
    ).toBeVisible();
    await user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '繼續' }));
    expect(await screen.findByText('windows · x86_64')).toBeVisible();
    expect(screen.getByText('不包含 /resume 對話歷史')).toBeVisible();
    expect(screen.getByText('會建立獨立的新帳號；原帳號不受影響。')).toBeVisible();
    const excluded =
      '保留沙箱裡的軟體與設定；不帶入舊專案關聯、開著的 Claude 對話與共用資料夾內容。';
    expect(screen.getByText(excluded)).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent(/Mac|鑰匙圈|Apple/);
    await user.click(screen.getByRole('button', { name: '匯入帳號' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(toast).toHaveBeenCalledWith(expect.objectContaining({ description: excluded }));
    unmount();
  });

  it('keeps the older archive scope honest', async () => {
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={vi.fn()} />,
      { connection: inspecting({ ...WINDOWS_SUMMARY, schema: 2 }) },
    );
    await user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '繼續' }));
    expect(await screen.findByText('已有這個帳號時不會匯入，也不會覆寫')).toBeVisible();
    expect(screen.queryByText('會建立獨立的新帳號；原帳號不受影響。')).not.toBeInTheDocument();
    unmount();
  });
});
