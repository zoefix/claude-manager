import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { InstanceState, InstanceStatus, InstanceView } from '@/ipc/types';
import { pretendPlatform, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TransferSection } from './TransferSection';

function stoppedAccount(): InstanceView {
  const view = sampleInstance('work');
  return {
    ...view,
    instance: { ...view.instance, shareSessions: true, syncHostSessions: true },
    status: {
      ...view.status,
      state: { kind: 'stopped' },
      sessions: 0,
    },
  };
}

describe('account environment transfer', () => {
  it.each([
    [false, false],
    [true, false],
    [false, true],
    [true, true],
  ])('allows stopped accounts with sharing=%s and host sync=%s', async (share, sync) => {
    const view = stoppedAccount();
    view.instance.shareSessions = share;
    view.instance.syncHostSessions = sync;
    const { user, unmount } = renderWithProviders(<TransferSection view={view} />);
    const button = await screen.findByRole('button', { name: '匯出帳號…' });
    await waitFor(() => expect(button).toBeEnabled());
    await user.click(button);
    expect(await screen.findByRole('heading', { name: '匯出「Work」' })).toBeVisible();
    expect(screen.getByRole('dialog')).toHaveTextContent('不包含/resume 對話歷史');
    unmount();
  });

  it('names Codex’s sign-in among what stays behind, where the account has Codex', async () => {
    const view = stoppedAccount();
    const claudes = renderWithProviders(<TransferSection view={view} />);
    expect(await screen.findByText('保留來源帳號，不含 /resume 對話歷史')).toBeVisible();
    expect(screen.queryByText(/Codex/)).toBeNull();
    claudes.unmount();

    view.instance.hasCodex = true;
    const { unmount } = renderWithProviders(<TransferSection view={view} />);
    expect(await screen.findByText('保留來源帳號，不含對話歷史和 Codex 的登入')).toBeVisible();
    unmount();
  });

  it.each<InstanceState>([
    { kind: 'starting', phase: 'startingLinux' },
    { kind: 'running' },
    { kind: 'stopping' },
    { kind: 'deleting' },
  ])('blocks a $kind Linux VM', async (state) => {
    const view = stoppedAccount();
    view.status.state = state;
    await expectBlocked(view.status);
  });

  it('blocks active sessions even when the VM reports stopped', async () => {
    const view = stoppedAccount();
    view.status.sessions = 1;
    await expectBlocked(view.status);
  });

  it.each<[string, Partial<InstanceStatus>, string]>([
    [
      'while its sandbox moves',
      { state: { kind: 'moving', to: '/Volumes/T7/x', stage: 'copying', stages: ['copying'] } },
      '搬完後才能匯出',
    ],
    [
      'while the disk its sandbox is on is away',
      {
        diskMissing: {
          path: '/Volumes/T7/x',
          cause: 'notConnected',
          since: '2026-01-02T03:04:05Z',
        },
      },
      '磁碟未連接',
    ],
  ])('waits %s, and says so', async (_, status, reason) => {
    const view = stoppedAccount();
    Object.assign(view.status, status);
    await expectBlocked(view.status, reason);
  });

  it('opens the Windows scope from the section on Windows', async () => {
    pretendPlatform('windows');
    const { user, unmount } = renderWithProviders(<TransferSection view={stoppedAccount()} />);
    const button = await screen.findByRole('button', { name: '匯出帳號…' });
    await waitFor(() => expect(button).toBeEnabled());
    expect(screen.getByText('保留來源帳號，不含 /resume 對話歷史')).toBeVisible();
    await user.click(button);
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('開著的 Claude 對話、共用資料夾內容');
    expect(dialog).toHaveTextContent('只能匯入 Windows x64 電腦');
    expect(dialog).not.toHaveTextContent(/Mac|鑰匙圈/);
    unmount();
  });

  it('imports another account from the same section, even while this one runs', async () => {
    const view = stoppedAccount();
    view.status.state = { kind: 'running' };
    const { user, unmount } = renderWithProviders(<TransferSection view={view} />);
    await user.click(await screen.findByRole('button', { name: '匯入帳號…' }));
    expect(await screen.findByRole('heading', { name: '匯入帳號環境' })).toBeVisible();
    unmount();
  });
});

describe('exporting a company-managed seat', () => {
  const REASON =
    '這個帳號登入的是公司管理的 Claude 帳號。公司不允許匯出、匯入或在這裡使用這類帳號的副本。如有需要，請洽詢公司。';

  it.each([
    ['signed in to such a seat', { copyRestricted: true }],
    ['an imported copy of one', { copyRestricted: true, copyBlocked: true }],
  ])('is not offered for an account %s, and says why', async (_, flags) => {
    const view = stoppedAccount();
    Object.assign(view.status, flags);
    const { user, unmount } = renderWithProviders(<TransferSection view={view} />);
    const button = await screen.findByRole('button', { name: '匯出帳號…' });
    expect(button).toBeDisabled();
    expect(screen.getByText(REASON)).toBeVisible();
    expect(screen.queryByText('先停止帳號並關閉工作階段')).toBeNull();
    expect(screen.queryByText('保留來源帳號，不含 /resume 對話歷史')).toBeNull();
    await user.click(button);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    // Bringing another account in is a separate matter.
    await user.click(screen.getByRole('button', { name: '匯入帳號…' }));
    expect(await screen.findByRole('heading', { name: '匯入帳號環境' })).toBeVisible();
    unmount();
  });

  it('gives the company’s reason over the stop-first hint while the account runs', async () => {
    const view = stoppedAccount();
    view.status.state = { kind: 'running' };
    view.status.sessions = 2;
    view.status.copyRestricted = true;
    const { unmount } = renderWithProviders(<TransferSection view={view} />);
    expect(await screen.findByText(REASON)).toBeVisible();
    expect(exportRow().queryByText('先停止帳號並關閉工作階段')).toBeNull();
    unmount();
  });

  it('reads in the interface language', async () => {
    const view = stoppedAccount();
    view.status.copyRestricted = true;
    const { unmount } = renderWithProviders(<TransferSection view={view} />, { language: 'en' });
    expect(await screen.findByRole('button', { name: 'Export account…' })).toBeDisabled();
    expect(
      screen.getByText(
        'This account is signed in to a company-managed Claude account. Your company doesn’t allow copies of these accounts to be exported, imported or used here. If you need one, ask your company.',
      ),
    ).toBeVisible();
    unmount();
  });
});

/** The row that exports: the one above it, about the sandbox's place, also asks to stop first. */
function exportRow() {
  const row = screen.getByRole('button', { name: '匯出帳號…' }).closest('[data-layout]');
  if (!(row instanceof HTMLElement)) throw new Error('no export row');
  return within(row);
}

async function expectBlocked(status: InstanceStatus, reason = '先停止帳號並關閉工作階段') {
  const { user, unmount } = renderWithProviders(
    <TransferSection view={{ ...stoppedAccount(), status }} />,
  );
  const button = await screen.findByRole('button', { name: '匯出帳號…' });
  expect(button).toBeDisabled();
  expect(exportRow().getByText(reason)).toBeVisible();
  await user.click(button);
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  unmount();
}
