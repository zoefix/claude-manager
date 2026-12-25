import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { AccountArchiveSummary, CreateAccountArchive, Language } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import * as toasts from '@/ui/Toast';
import { CreateAccountArchiveSheet } from './CreateAccountArchiveSheet';
import { ImportAccountArchiveSheet } from './ImportAccountArchiveSheet';

const PASSWORD = 'correct horse battery';
const GOES =
  '會帶走你寫的設定、指令、技能和子代理，設定裡寫的金鑰也在內。不帶登入、對話、圖片和工作樹，匯入後要重新登入 Codex。';
const TREES = 'Codex 的 3 個工作樹不會帶走';

let connection: MockConnection;
let dispose = () => {};
beforeEach(() => {
  connection = createMockConnection({ live: false, latency: 0 });
});
afterEach(() => {
  dispose();
  dispose = () => {};
  vi.restoreAllMocks();
});

const dialog = () => within(screen.getByRole('dialog'));

describe('exporting an account with Codex', () => {
  /** Research, which is stopped, with its Codex signed in. */
  function open({ language }: { language?: Language } = {}) {
    connection.scenarios.codex.play(4, 'signedIn');
    const calls = vi.spyOn(connection.client, 'call');
    const closed = vi.fn();
    const view = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.research} isOpen onOpenChange={closed} />,
      { connection, language },
    );
    dispose = view.unmount;
    const asked = () =>
      calls.mock.calls.flatMap(([method, params]) =>
        method === 'account.archive.create' ? [params as CreateAccountArchive] : [],
      );
    return { ...view, asked, closed };
  }

  async function save(user: ReturnType<typeof open>['user']) {
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '匯出帳號…' }));
  }

  it('says what goes along, what does not and what to do then, before anything is done', async () => {
    const { user, asked, closed } = open();
    expect(await screen.findByText(GOES)).toBeVisible();
    expect(screen.getByText('所有對話、舊專案關聯和共用資料夾的內容')).toBeVisible();
    expect(screen.queryByText(/\/resume/)).toBeNull();
    expect(asked()).toEqual([]);
    await save(user);
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(asked()).toMatchObject([{ withoutCodexWorktrees: false }]);
  });

  it('says nothing of Codex for an account without it', async () => {
    dispose = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
      { connection },
    ).unmount;
    expect(await screen.findByRole('heading', { name: '匯出「Work」' })).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent('Codex');
  });

  it('asks about worktrees that stay behind, and goes on with the same file and password', async () => {
    connection.scenarios.codexStays('worktrees');
    const { user, asked, closed } = open();
    await save(user);
    expect(await dialog().findByRole('alert')).toHaveTextContent(TREES);
    expect(dialog().getByText(/沙箱的 ~\/\.codex\/worktrees/)).toBeVisible();
    // It is a question: nothing went wrong, and there is no form to fill in once more.
    expect(dialog().queryByText('詳細資訊')).toBeNull();
    expect(dialog().queryByLabelText('密碼')).toBeNull();
    expect(dialog().queryByRole('button', { name: '匯出帳號…' })).toBeNull();
    await waitFor(() => expect(dialog().getByRole('button', { name: '取消' })).toHaveFocus());
    expect(closed).not.toHaveBeenCalled();

    await user.click(dialog().getByRole('button', { name: '仍然匯出' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    const [first, second, ...more] = asked();
    expect(more).toEqual([]);
    expect(first).toMatchObject({ password: PASSWORD, withoutCodexWorktrees: false });
    expect(second).toEqual({
      ...first,
      withoutCodexWorktrees: true,
      operation: expect.not.stringMatching(first?.operation ?? ''),
    });
  });

  it('copies nothing when they are to be seen to first', async () => {
    connection.scenarios.codexStays('worktrees');
    const { user, asked, closed } = open();
    await save(user);
    await dialog().findByRole('alert');
    await user.click(dialog().getByRole('button', { name: '取消' }));
    expect(closed).toHaveBeenCalledWith(false);
    expect(asked()).toHaveLength(1);
  });

  it('says why one with its sign-in in the keyring stays, and leads to where to sign out', async () => {
    connection.scenarios.codexStays('keyring');
    const { user, asked } = open();
    await save(user);
    expect(
      await dialog().findByText('Codex 的登入存在沙箱的金鑰環裡，這個帳號暫時匯不出來'),
    ).toBeVisible();
    expect(dialog().getByText(/^這樣的登入拿不出來，會跟著副本走。/)).toBeVisible();
    expect(dialog().queryByLabelText('密碼')).toBeNull();
    expect(dialog().queryByRole('button', { name: /匯出|重試/ })).toBeNull();
    const [, close] = dialog().getAllByRole('button', { name: '關閉' });
    await waitFor(() => expect(close).toHaveFocus());
    await user.click(dialog().getByRole('button', { name: '前往 Codex 設定' }));
    expect(await screen.findByRole('tab', { name: /^Codex/, selected: true })).toBeVisible();
    expect(asked()).toHaveLength(1);
  });

  it('reads in the interface language, with no word of the Mac on Windows', async () => {
    pretendPlatform('windows');
    connection.scenarios.codexStays('worktrees');
    const { user } = open({ language: 'en' });
    expect(
      await screen.findByText(/^Takes along the settings, instructions, skills/),
    ).toBeVisible();
    await user.type(screen.getByLabelText('Password'), PASSWORD);
    await user.type(screen.getByLabelText('Enter it again'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Export account…' }));
    expect(await screen.findByText('Codex worktrees that stay behind: 3')).toBeVisible();
    expect(dialog().getByRole('button', { name: 'Export anyway' })).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent(/\bMac\b|keychain/i);
  });
});

describe('importing the copy of an account with Codex', () => {
  const SUMMARY: AccountArchiveSummary = {
    schema: 6,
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
    externalFolders: [],
  };

  async function unlock(has: Pick<AccountArchiveSummary, 'hasClaude' | 'hasCodex'>) {
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.inspect') return Promise.resolve({ ...SUMMARY, ...has });
      if (method === 'account.archive.import') {
        return Promise.resolve({ id: ids.work, name: 'Work', slot: 5, externalFolders: [] });
      }
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const closed = vi.fn();
    const view = renderWithProviders(<ImportAccountArchiveSheet isOpen onOpenChange={closed} />, {
      connection,
    });
    dispose = view.unmount;
    await view.user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await view.user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await view.user.click(screen.getByRole('button', { name: '繼續' }));
    await screen.findByText('沙箱磁碟與帳號資料');
    return { ...view, closed };
  }

  it.each([
    ['alone', { hasClaude: false, hasCodex: true }],
    ['beside Claude', { hasClaude: true, hasCodex: true }],
  ])('says to sign in to Codex again, before and after: %s', async (_, has) => {
    const toast = vi.spyOn(toasts, 'showToast');
    const { user, closed } = await unlock(has);
    expect(dialog().getByText('匯入後要重新登入')).toBeVisible();
    expect(dialog().getByText('不包含對話歷史')).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent(/\/resume|Claude 對話/);
    await user.click(screen.getByRole('button', { name: '匯入帳號' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(toast).toHaveBeenCalledWith(
      expect.objectContaining({ description: '啟動帳號後，要重新登入 Codex。' }),
    );
  });

  it('says nothing of it for one with Claude alone', async () => {
    await unlock({ hasClaude: true, hasCodex: false });
    expect(dialog().getByText('不包含 /resume 對話歷史')).toBeVisible();
    expect(dialog().queryByText(/重新登入/)).toBeNull();
    expect(screen.getByRole('dialog')).not.toHaveTextContent('Codex');
  });
});
