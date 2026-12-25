import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { sshIds } from '@/ipc/mock/sshServers';
import type { NewSshServer, TestSshServer, UpdateSshServer } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SshServerEditorSheet } from './SshServerEditorSheet';

type Call = { method: string; params: unknown };

function record(connection: MockConnection): Call[] {
  const calls: Call[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    calls.push({ method, params });
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return calls;
}

function paramsOf<T>(calls: Call[], method: string, index = 0): T {
  return calls.filter((entry) => entry.method === method)[index]?.params as T;
}

function open(serverId?: string) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const calls = record(connection);
  const view = renderWithProviders(
    <SshServerEditorSheet isOpen onOpenChange={() => {}} serverId={serverId} />,
    { connection },
  );
  return { ...view, calls };
}

async function pasteCommand(user: ReturnType<typeof open>['user'], text: string) {
  await user.click(await screen.findByRole('textbox', { name: '貼上 SSH 指令' }));
  await user.paste(text);
}

describe('the SSH server editor', () => {
  it('fills the fields from a pasted ssh command, but not from half-typed text', async () => {
    const { user, unmount } = open();
    const field = await screen.findByRole('textbox', { name: '貼上 SSH 指令' });
    await user.type(field, 'ssh -p 2');
    expect(screen.getByRole('textbox', { name: '位址' })).toHaveValue('');
    await user.clear(field);
    await user.paste('ssh -p 2222 deploy@build.example.com');
    expect(screen.getByRole('textbox', { name: '位址' })).toHaveValue('build.example.com');
    expect(screen.getByRole('textbox', { name: '連接埠' })).toHaveValue('2222');
    expect(screen.getByRole('textbox', { name: '使用者名稱' })).toHaveValue('deploy');
    expect(screen.getByRole('textbox', { name: '名稱' })).toHaveValue('build');
    expect(screen.getByText('已填入下方欄位')).toBeVisible();

    await user.type(field, 'not a command{Enter}');
    expect(await screen.findByText('看不懂這個指令。也接受 user@host:port。')).toBeVisible();
    unmount();
  });

  it('explains what is missing before anything is sent', async () => {
    const { user, calls, unmount } = open();
    await user.click(await screen.findByRole('button', { name: '新增' }));
    expect(await screen.findByText('請用 1 到 64 個英文字母、數字或 . _ -。')).toBeVisible();
    expect(screen.getByText('請輸入有效的主機名稱或 IP 位址。')).toBeVisible();
    expect(screen.getByText('請輸入使用者名稱，不能有空白。')).toBeVisible();

    await user.type(screen.getByRole('textbox', { name: '名稱' }), 'STAGING');
    expect(await screen.findByText('已經有伺服器叫「STAGING」了。')).toBeVisible();

    await user.click(screen.getByRole('radio', { name: '私鑰' }));
    await user.click(screen.getByRole('button', { name: '新增' }));
    expect(await screen.findByText('請選擇私鑰檔案，或貼上私鑰。')).toBeVisible();
    await user.click(screen.getByRole('radio', { name: '經跳板伺服器' }));
    await user.click(screen.getByRole('button', { name: '新增' }));
    expect(await screen.findByText('請選擇跳板伺服器。')).toBeVisible();
    expect(calls.some((entry) => entry.method === 'sshServer.add')).toBe(false);
    unmount();
  });

  it('shows the host key before signing in, tests again with it, and saves it', async () => {
    const { user, calls, unmount } = open();
    await pasteCommand(user, 'ssh deploy@build.example.com');
    await user.click(screen.getByRole('radio', { name: '密碼' }));
    await user.type(
      screen.getByLabelText('密碼', { selector: 'input[type="password"]' }),
      'hunter2',
    );
    await user.click(screen.getByRole('button', { name: '測試連線' }));

    const card = await screen.findByRole('region', { name: '第一次連到這台伺服器' });
    const first = paramsOf<TestSshServer>(calls, 'sshServer.test');
    expect(first.acceptHostKey).toBeNull();
    expect(first.draft).toMatchObject({
      base: null,
      host: 'build.example.com',
      port: 22,
      user: 'deploy',
      auth: { kind: 'password', password: 'hunter2' },
      route: { kind: 'direct' },
    });

    await user.click(within(card).getByRole('button', { name: '信任並繼續' }));
    expect(await screen.findByText(/^已連線 · /)).toBeVisible();
    const accepted = paramsOf<TestSshServer>(calls, 'sshServer.test', 1).acceptHostKey;
    expect(accepted).toMatch(/^ssh-ed25519 /);

    await user.click(screen.getByRole('button', { name: '新增' }));
    await waitFor(() => expect(paramsOf(calls, 'sshServer.add')).toBeDefined());
    expect(paramsOf<NewSshServer>(calls, 'sshServer.add')).toMatchObject({
      name: 'build',
      hostKey: accepted,
      auth: { kind: 'password', password: 'hunter2' },
      accounts: [],
    });
    expect(await screen.findByText('已新增「build」。')).toBeVisible();
    unmount();
  });

  it('asks about the host key first when saving signs in to install the key', async () => {
    const { user, calls, unmount } = open();
    await pasteCommand(user, 'ssh deploy@build.example.com');
    await user.type(
      screen.getByLabelText('伺服器密碼（只用這一次，不會保存）', {
        selector: 'input[type="password"]',
      }),
      'hunter2',
    );
    await user.click(screen.getByRole('button', { name: '新增' }));
    const card = await screen.findByRole('region', { name: '第一次連到這台伺服器' });
    expect(screen.getByText('先確認伺服器的身分，才能用密碼把公鑰加上去。')).toBeVisible();
    expect(calls.some((entry) => entry.method === 'sshServer.add')).toBe(false);
    // The test signs in the way saving will: with the password, not a key that isn't there yet.
    expect(paramsOf<TestSshServer>(calls, 'sshServer.test').draft?.auth).toEqual({
      kind: 'password',
      password: 'hunter2',
    });

    await user.click(within(card).getByRole('button', { name: '信任並繼續' }));
    expect(await screen.findByText('已把公鑰加到「build」。')).toBeVisible();
    const added = paramsOf<NewSshServer>(calls, 'sshServer.add');
    expect(added.auth).toEqual({ kind: 'generate', installPassword: 'hunter2' });
    expect(added.hostKey).toBe(paramsOf<TestSshServer>(calls, 'sshServer.test', 1).acceptHostKey);
    unmount();
  });

  it('lets every account in at once, or none, and sends them in account order', async () => {
    const { user, calls, unmount } = open();
    await pasteCommand(user, 'ssh deploy@build.example.com');
    const all = await screen.findByRole('switch', { name: '讓所有帳號使用' });
    await user.click(all);
    for (const name of ['Work', 'Personal', 'Client A', 'Research']) {
      expect(screen.getByRole('switch', { name: `讓 ${name} 使用` })).toBeChecked();
    }
    await user.click(all);
    expect(screen.getByRole('switch', { name: '讓 Work 使用' })).not.toBeChecked();
    await user.click(screen.getByRole('switch', { name: '讓 Research 使用' }));
    await user.click(screen.getByRole('switch', { name: '讓 Work 使用' }));
    expect(all).not.toBeChecked();
    expect(
      screen.getByText('開啟的帳號可以在這台伺服器執行任何指令與傳檔，不需再經你確認。'),
    ).toBeVisible();

    await user.click(screen.getByRole('button', { name: '新增' }));
    await waitFor(() => expect(paramsOf(calls, 'sshServer.add')).toBeDefined());
    expect(paramsOf<NewSshServer>(calls, 'sshServer.add').accounts).toEqual([
      ids.work,
      ids.research,
    ]);
    unmount();
  });

  it('shows the generated public key to copy when no password installs it', async () => {
    const { user, calls, unmount } = open();
    await pasteCommand(user, 'ssh deploy@build.example.com');
    await user.click(screen.getByRole('button', { name: '新增' }));
    const panel = await screen.findByRole('dialog', { name: '已新增「build」' });
    expect(paramsOf<NewSshServer>(calls, 'sshServer.add').auth).toEqual({
      kind: 'generate',
      installPassword: null,
    });
    expect(within(panel).getByText(/^ssh-ed25519 /)).toBeVisible();
    expect(within(panel).getByRole('button', { name: '複製公鑰' })).toBeVisible();
    expect(within(panel).getByRole('button', { name: '加到伺服器' })).toBeDisabled();
    unmount();
  });

  it('keeps a saved password unless a new one is typed, and changes access on its own', async () => {
    const { user, calls, unmount } = open(sshIds.staging);
    const password = await screen.findByLabelText('密碼', { selector: 'input[type="password"]' });
    expect(password).toHaveAttribute('placeholder', '已存在鑰匙圈，留白則沿用');
    await user.click(screen.getByRole('switch', { name: '讓 Research 使用' }));
    await user.click(screen.getByRole('button', { name: '儲存' }));
    expect(await screen.findByText('已儲存「staging」。')).toBeVisible();
    expect(paramsOf<UpdateSshServer>(calls, 'sshServer.update')).toMatchObject({
      server: sshIds.staging,
      auth: { kind: 'keep' },
      hostKey: null,
    });
    expect(paramsOf(calls, 'sshServer.setAccess')).toEqual({
      server: sshIds.staging,
      accounts: [ids.work, ids.personal, ids.research],
    });
    unmount();
  });
});
