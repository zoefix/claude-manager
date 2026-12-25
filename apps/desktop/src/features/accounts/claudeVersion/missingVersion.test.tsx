import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { SetupChecklist } from '@/features/workspace/SetupChecklist';
import { i18n } from '@/i18n';
import { apiError } from '@/ipc/errors';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { statusDetail } from '../accountStatus';

/** Research, running, after its start found no Claude Code 2.1.999 to install. */
function missing(): InstanceView {
  const view = sampleInstance('research');
  return {
    ...view,
    instance: { ...view.instance, claudeVersion: '2.1.999' },
    status: {
      ...view.status,
      state: { kind: 'running' },
      proxyHealth: 'healthy',
      setup: {
        kind: 'failed',
        error: apiError('claude_version_unavailable', 'no such release', {
          account: 'Research',
          version: '2.1.999',
        }),
      },
      claudeCode: { pinned: '2.1.999' },
    },
  };
}

describe('a pinned version with no release', () => {
  it('is named in the account’s status instead of a retry', () => {
    const context = {
      t: i18n.getFixedT('zh-TW'),
      language: 'zh-TW',
      proxy: undefined,
      progress: undefined,
      now: Date.now(),
      duration: () => '',
      relative: () => '',
    } as const;
    expect(statusDetail(missing(), context)[0]).toBe('無法安裝 Claude Code 2.1.999');
  });

  it('asks for another version where setup waits, and opens the setting for it', async () => {
    const { user, unmount } = renderWithProviders(<SetupChecklist view={missing()} />);
    expect(
      await screen.findByText('Claude Code 沒有 2.1.999 這個版本，請改選其他版本或最新版。'),
    ).toBeVisible();
    expect(screen.queryByText('上次安裝沒有完成，正在重試…')).toBeNull();

    await user.click(screen.getByRole('button', { name: '選擇版本' }));
    expect(await screen.findByRole('dialog', { name: /Research/ })).toBeVisible();
    expect(screen.getByRole('tab', { name: '一般', selected: true })).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: '版本' })).toBeInTheDocument();
    unmount();
  });
});

/** Research, running 2.1.325, after its start could not switch it to 2.1.330. */
function stuck(): InstanceView {
  const view = missing();
  return {
    ...view,
    instance: { ...view.instance, claudeVersion: '2.1.330' },
    status: {
      ...view.status,
      setup: {
        kind: 'failed',
        error: apiError('claude_version_switch_failed', 'cannot switch', {
          account: 'Research',
          version: '2.1.330',
          detail: 'the download stopped',
        }),
      },
      claudeCode: { version: '2.1.325', pinned: '2.1.330' },
    },
  };
}

describe('a pinned version that could not be switched to', () => {
  it('says the switch failed rather than that Claude Code is missing', () => {
    const context = {
      t: i18n.getFixedT('zh-TW'),
      language: 'zh-TW',
      proxy: undefined,
      progress: undefined,
      now: Date.now(),
      duration: () => '',
      relative: () => '',
    } as const;
    expect(statusDetail(stuck(), context)[0]).toBe('無法切換到 Claude Code 2.1.330');
  });

  it('says the old version stays and offers another version where setup waits', async () => {
    const { unmount } = renderWithProviders(<SetupChecklist view={stuck()} />);
    expect(
      await screen.findByText(
        '無法切換到 Claude Code 2.1.330，原本的版本還在。稍後會再試一次，也可以改選其他版本。',
      ),
    ).toBeVisible();
    expect(screen.getByRole('button', { name: '選擇版本' })).toBeVisible();
    unmount();
  });
});
