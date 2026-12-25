import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { InstanceView } from '@/ipc/types';
import { idleAccount } from '@/test/disks';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountRow } from './AccountRow';
import { T7, unplugged } from './disk/missingDiskTestKit';

async function work(isEnded: boolean) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.signInEnded(1, isEnded);
  const views = await connection.client.call('instance.list', null);
  const view = views.find((each) => each.instance.slot === 1);
  if (!view) throw new Error('no Work');
  return { connection, view };
}

describe('an account signed in from Claude Desktop', () => {
  it('names the account and says where its sign-in is', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.seatFromDesktop(1);
    const views = await connection.client.call('instance.list', null);
    const view = views.find((each) => each.instance.slot === 1);
    if (!view) throw new Error('no Work');
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    const login = (await screen.findByText('me@example.com')).closest('p');
    expect(login).toHaveAttribute('title', '從桌面版登入');
    expect(login).toHaveTextContent('me@example.com從桌面版登入');
    unmount();
  });

  it('says nothing of it for a sign-in of Claude Code’s own', async () => {
    const { connection, view } = await work(false);
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    const login = (await screen.findByText('me@example.com')).closest('p');
    expect(login).not.toHaveAttribute('title');
    expect(login).toHaveTextContent(/^me@example\.com$/);
    unmount();
  });
});

describe('an account whose Claude Code sign-in ended', () => {
  it('still names the account, says it needs to sign in again, and signs in right there', async () => {
    const { connection, view } = await work(true);
    expect(view.status.signInEnded).toBe(true);
    const email = view.status.signedInAs;
    if (!email) throw new Error('Work names no account');
    const { user, unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    const notice = await screen.findByRole('status');
    expect(
      within(notice).getByText(
        'Work 的 Claude CLI 登入已結束。重新登入之前，不會派協作任務給 Claude。',
      ),
    ).toBeVisible();
    const signIn = within(notice).getByRole('button', { name: '登入 CLI' });
    const login = screen.getByText(email).closest('p');
    expect(login).toHaveAttribute('data-sign-in-ended');
    expect(login).toHaveAttribute('title', '需要重新登入');
    await user.click(signIn);
    expect(await screen.findByRole('dialog', { name: '登入 CLI' })).toBeVisible();
    unmount();
  });

  it('says nothing of it once signed in again', async () => {
    const { connection, view } = await work(false);
    expect(view.status.signInEnded).toBeUndefined();
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    await waitFor(() => expect(screen.getByText(view.instance.name)).toBeVisible());
    expect(screen.queryByText(/登入已結束/)).toBeNull();
    expect(screen.queryByRole('button', { name: '登入 CLI' })).toBeNull();
    unmount();
  });

  it('says nothing of it while the account works with 桌面版', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(1, 'both');
    const views = await connection.client.call('instance.list', null);
    const view = views.find((each) => each.instance.slot === 1);
    if (!view?.status.engines) throw new Error('no Work');
    const { cli, desktop } = view.status.engines;
    view.status.signInEnded = true;
    view.status.engines = { cli: { ...cli, state: 'ended' }, desktop, auto: 'desktop' };
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    await waitFor(() => expect(screen.getByText(view.instance.name)).toBeVisible());
    expect(screen.queryByRole('button', { name: '登入 CLI' })).toBeNull();
    unmount();
  });
});

describe('an account signed in as two people', () => {
  async function row(which: 'both' | 'same' | 'bothUnauthorized') {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(2, which);
    const views = await connection.client.call('instance.list', null);
    const view = views.find((each) => each.instance.slot === 2);
    if (!view) throw new Error('no Personal');
    return renderWithProviders(<AccountRow view={view} />, { connection });
  }

  it('names both, and says which is 桌面版’s', async () => {
    const { unmount } = await row('both');
    expect(await screen.findByText('CLI：hello@example.net')).toBeInTheDocument();
    expect(screen.getByText('桌面版：studio@example.com')).toBeInTheDocument();
    unmount();
  });

  it('says of 桌面版’s that it needs an authorization', async () => {
    const { unmount } = await row('bothUnauthorized');
    const line = (await screen.findByText('studio@example.com')).closest('p');
    expect(line).toHaveAttribute('title', '桌面版：studio@example.com，要授權一次');
    unmount();
  });

  it('names one sign-in once', async () => {
    const { unmount } = await row('same');
    expect(await screen.findByText('hello@example.net')).toBeVisible();
    expect(screen.queryByText(/^桌面版：/)).toBeNull();
    unmount();
  });
});

describe('an account whose disk is missing', () => {
  it('says so once, in place of its state, and can neither start nor open anything', async () => {
    const view = unplugged();
    const params = { reason: 'not_connected', path: T7 };
    const failed = {
      ...view,
      status: {
        ...view.status,
        state: { kind: 'failed', error: { code: 'disk_missing', message: 'missing', params } },
      },
    } satisfies InstanceView;
    const { unmount } = renderWithProviders(<AccountRow view={failed} />);
    expect(
      await screen.findByRole('link', { name: 'Research，claude4，磁碟未連接' }),
    ).toBeVisible();
    expect(screen.getByText(/^自 .+ 起$/)).toBeVisible();
    expect(screen.getAllByText('磁碟「T7」未連接')).toHaveLength(1);
    for (const name of ['啟動', '開啟 Research 的 Chrome', '開啟 Research 的桌面版']) {
      expect(screen.getByRole('button', { name })).toBeDisabled();
    }
    unmount();
  });
});

describe('an account whose sandbox is being moved', () => {
  it('says so, and leaves nothing to press that needs the sandbox', async () => {
    const work = sampleInstance('work');
    const view = {
      ...work,
      status: {
        ...work.status,
        state: { kind: 'moving', to: T7, stage: 'waiting', stages: ['waiting', 'copying'] },
      },
    } satisfies InstanceView;
    const { user, unmount } = renderWithProviders(<AccountRow view={view} />);
    expect(await screen.findByRole('link', { name: 'Work，claude1，正在搬移' })).toBeVisible();
    expect(screen.getByText('排隊中')).toBeVisible();
    for (const name of ['啟動', '開啟 Work 的 Chrome', '開啟 Work 的桌面版']) {
      expect(screen.getByRole('button', { name })).toBeDisabled();
    }
    await user.click(screen.getByRole('button', { name: 'Work 的動作' }));
    for (const name of [/^啟動/, /^重新啟動/, /^停止/, /刪除/]) {
      expect(await screen.findByRole('menuitem', { name })).toHaveAttribute(
        'aria-disabled',
        'true',
      );
    }
    unmount();
  });

  it('leads from the row to how far it is', async () => {
    const view = idleAccount('work');
    view.status.state = { kind: 'moving', to: T7, stage: 'copying', stages: ['copying'] };
    const { user, unmount } = renderWithProviders(<AccountRow view={view} />);
    expect(await screen.findByText(`正在搬到 ${T7}`)).toBeVisible();
    await user.click(screen.getByRole('button', { name: '檢視進度' }));
    expect(await screen.findByRole('dialog', { name: '搬移「Work」的沙箱' })).toBeVisible();
    unmount();
  });
});
