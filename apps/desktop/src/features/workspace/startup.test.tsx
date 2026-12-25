import { act, screen } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { statusDetail } from '@/features/accounts/accountStatus';
import { waitingFor } from '@/features/terminal/TabContent';
import { i18n } from '@/i18n';
import type { BootPhase, CodexSetup, InstanceStatus, InstanceView, SetupState } from '@/ipc/types';
import { codexAlone, codexBeside, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { BootChecklist, bootSteps } from './BootChecklist';
import { SetupChecklist, setupStepIndex } from './SetupChecklist';

function installing(setup: SetupState, proxyHealth: InstanceStatus['proxyHealth'] = 'healthy') {
  const view = sampleInstance('research');
  return {
    ...view,
    status: { ...view.status, state: { kind: 'running' }, setup, proxyHealth },
  } satisfies InstanceView;
}

/** The same with Codex alone, whose own install comes after what Linux needs. */
function installingCodex(setup: SetupState, codex: CodexSetup): InstanceView {
  const view = codexAlone(installing(setup));
  return {
    ...view,
    status: { ...view.status, codex: { setup: codex, signIn: { kind: 'unread' } } },
  };
}

describe('the boot steps', () => {
  it('put Linux’s first-boot setup where the daemon runs it, so finished steps stay done', () => {
    const steps = bootSteps(new Set(['checkingProxy', 'firstTimeSetup']));
    expect(steps).toEqual([
      'checkingProxy',
      'preparingDisk',
      'startingLinux',
      'waitingForLinux',
      'firstTimeSetup',
      'connectingFolders',
      'ready',
    ]);
  });

  it('show the firmware tidying its settings only on the boots that do it', () => {
    expect(bootSteps(new Set(['startingLinux']))).not.toContain('tidyingFirmware');
    expect(bootSteps(new Set(['startingLinux', 'tidyingFirmware']))).toEqual([
      'checkingProxy',
      'preparingDisk',
      'startingLinux',
      'tidyingFirmware',
      'waitingForLinux',
      'connectingFolders',
      'ready',
    ]);
  });

  it('put the download where the daemon runs it, after a check that the time zone hangs on', () => {
    const [first, second] = bootSteps(new Set(['checkingProxy', 'waitingForDownload']));
    expect([first, second]).toEqual(['checkingProxy', 'waitingForDownload']);
    const [usual, next] = bootSteps(new Set(['waitingForDownload', 'checkingProxy']));
    expect([usual, next]).toEqual(['waitingForDownload', 'checkingProxy']);
  });

  it('take nothing back when the proxy is checked once more after the download', async () => {
    const view = sampleInstance('clientA');
    let goTo: (phase: BootPhase) => void = () => {};
    function Start() {
      const [phase, setPhase] = useState<BootPhase>('checkingProxy');
      goTo = setPhase;
      const state = { kind: 'starting', phase } as const;
      return <BootChecklist view={{ ...view, status: { ...view.status, state } }} />;
    }
    const { unmount } = renderWithProviders(<Start />);
    await screen.findByRole('listitem', { name: '檢查代理伺服器，進行中' });
    const firstThree = () =>
      screen
        .getAllByRole('listitem')
        .slice(0, 3)
        .map((step) => step.getAttribute('aria-label'));

    act(() => goTo('waitingForDownload'));
    expect(firstThree()).toEqual([
      '檢查代理伺服器，已完成',
      '等待沙箱下載完成，進行中',
      '準備磁碟，尚未開始',
    ]);
    act(() => goTo('checkingProxy'));
    expect(firstThree()).toEqual([
      '檢查代理伺服器，進行中',
      '等待沙箱下載完成，已完成',
      '準備磁碟，尚未開始',
    ]);
    act(() => goTo('preparingDisk'));
    expect(firstThree()).toEqual([
      '檢查代理伺服器，已完成',
      '等待沙箱下載完成，已完成',
      '準備磁碟，進行中',
    ]);
    unmount();
  });
});

describe('a start that waits for the proxy', () => {
  const checking = { kind: 'starting', phase: 'checkingProxy' } as const;
  const startingWith = (isTimezoneSettled: boolean): InstanceView => {
    const view = sampleInstance('clientA');
    return {
      instance: { ...view.instance, isTimezoneSettled },
      status: { ...view.status, state: checking },
    };
  };
  const WHY = '等代理連上，確認它的位置，用來定這個帳號的時區';

  it.each([
    [false, '正在連線到代理「Singapore」，確認它的位置，用來定時區…'],
    [true, '正在連線到代理伺服器「Singapore」…'],
  ])('says why only while the time zone hangs on it (settled: %s)', async (isSettled, text) => {
    const view = startingWith(isSettled);
    const { unmount, connection } = renderWithProviders(<BootChecklist view={view} />);
    await screen.findByRole('listitem', { name: '檢查代理伺服器，進行中' });
    expect(screen.queryAllByText(WHY)).toHaveLength(isSettled ? 0 : 1);
    const proxies = await connection.client.call('proxy.list', null);
    const proxy = proxies.find((candidate) => candidate.id === view.instance.proxyId);
    const context = {
      t: i18n.t,
      language: 'zh-TW' as const,
      proxy,
      progress: undefined,
      now: 0,
      duration: String,
      relative: String,
    };
    expect(statusDetail(view, context)).toEqual([text]);
    unmount();
  });
});

describe('a tab waiting for its session', () => {
  const running = installing({ kind: 'running', step: 'claudeCode' }).status;

  it('shows Claude Code’s install in a Claude tab instead of a bare spinner', () => {
    expect(waitingFor({ kind: 'claude', phase: 'starting' }, running)).toBe('setup');
    expect(waitingFor({ kind: 'claude', phase: 'connecting' }, running)).toBe('setup');
  });

  it('keeps the spinner for shells, which open while setup runs', () => {
    expect(waitingFor({ kind: 'shell', phase: 'connecting' }, running)).toBe('connecting');
  });

  it('shows the boot while the account starts, and nothing once the session runs', () => {
    const starting = { ...running, state: { kind: 'starting', phase: 'waitingForLinux' } } as const;
    expect(waitingFor({ kind: 'claude', phase: 'starting' }, starting)).toBe('boot');
    expect(waitingFor({ kind: 'claude', phase: 'ready' }, running)).toBeNull();
  });

  it('shows the setup of an account with Codex alone in the same way, until Codex is there', () => {
    const tab = { kind: 'claude', phase: 'starting', provider: 'codex' } as const;
    const inside = (setup: SetupState, codex: CodexSetup) => {
      const { status, instance } = installingCodex(setup, codex);
      return waitingFor(tab, status, instance);
    };
    expect(inside({ kind: 'running', step: 'packages' }, { kind: 'waiting' })).toBe('setup');
    expect(inside({ kind: 'done' }, { kind: 'installing', percent: 42 })).toBe('setup');
    expect(inside({ kind: 'done' }, { kind: 'ready' })).toBe('connecting');
  });

  it('keeps the line for an agent that comes beside another', () => {
    const { status, instance } = codexBeside(installing({ kind: 'done' }), 'installing');
    const tab = { kind: 'claude', phase: 'starting', provider: 'codex' } as const;
    expect(waitingFor(tab, status, instance)).toBe('connecting');
  });

  it('falls back to the spinner once Claude Code is installed', () => {
    const done = { ...running, setup: { kind: 'done' } } as const;
    expect(waitingFor({ kind: 'claude', phase: 'connecting' }, done)).toBe('connecting');
  });
});

describe('first-time setup', () => {
  it('follows the daemon’s steps and starts over after a failed attempt', () => {
    expect(setupStepIndex({ kind: 'pending' })).toBe(0);
    expect(setupStepIndex({ kind: 'running', step: 'packages' })).toBe(1);
    expect(setupStepIndex({ kind: 'running', step: 'claudeCode' })).toBe(2);
    expect(setupStepIndex({ kind: 'failed', error: { code: 'internal', message: 'x' } })).toBe(0);
    expect(setupStepIndex({ kind: 'done' })).toBe(3);
  });

  it('lists each step with its status and offers a shell meanwhile', async () => {
    const onOpenShell = vi.fn();
    const { user } = renderWithProviders(
      <SetupChecklist
        view={installing({ kind: 'running', step: 'packages' }, 'degraded')}
        onOpenShell={onOpenShell}
      />,
    );

    expect(
      await screen.findByRole('heading', { name: '正在為 Research 安裝 Claude Code' }),
    ).toBeInTheDocument();
    const steps = screen.getByRole('list', { name: '安裝步驟' });
    expect(steps).toBeInTheDocument();
    expect(screen.getByRole('listitem', { name: '沙箱已啟動，已完成' })).toBeInTheDocument();
    expect(screen.getByRole('listitem', { name: '準備系統，已完成' })).toBeInTheDocument();
    expect(screen.getByRole('listitem', { name: '安裝必要套件，進行中' })).toBeInTheDocument();
    expect(
      screen.getByRole('listitem', { name: '下載並安裝 Claude Code，尚未開始' }),
    ).toBeInTheDocument();
    expect(screen.getByText('代理伺服器回應較慢，安裝會久一點')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '先開 Shell' }));
    expect(onOpenShell).toHaveBeenCalledOnce();
  });

  it('ends with Codex in an account without Claude', async () => {
    const steps = () =>
      screen.getAllByRole('listitem').map((step) => step.getAttribute('aria-label'));
    const first = installingCodex({ kind: 'running', step: 'packages' }, { kind: 'waiting' });
    const early = renderWithProviders(<SetupChecklist view={first} />);
    await screen.findByRole('heading', { name: '正在為 Research 安裝 Codex' });
    expect(steps()).toEqual([
      '沙箱已啟動，已完成',
      '準備系統，已完成',
      '安裝必要套件，進行中',
      '下載並安裝 Codex，尚未開始',
    ]);
    expect(early.container).not.toHaveTextContent('Claude');
    early.unmount();

    const then = installingCodex({ kind: 'done' }, { kind: 'installing', percent: 42 });
    const late = renderWithProviders(<SetupChecklist view={then} />);
    await screen.findByRole('heading', { name: '正在為 Research 安裝 Codex' });
    expect(steps().slice(2)).toEqual(['安裝必要套件，已完成', '下載並安裝 Codex，進行中']);
    expect(screen.getByRole('progressbar', { name: '下載並安裝 Codex' })).toHaveAttribute(
      'aria-valuenow',
      '42',
    );
    late.unmount();
  });

  it('says when the proxy refuses the download, with the way to fix it', async () => {
    const { user, unmount } = renderWithProviders(
      <SetupChecklist view={installing({ kind: 'running', step: 'claudeCode' }, 'authFailed')} />,
    );
    expect(await screen.findByText('代理伺服器拒絕了帳號密碼')).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: '編輯代理伺服器' }));
    expect(await screen.findByRole('dialog')).toBeVisible();
    unmount();
  });

  it('sends the person to the administrator when the company’s proxy refuses it', async () => {
    const view = installing({ kind: 'running', step: 'claudeCode' }, 'authFailed');
    const managed = { ...view, proxyHidden: true, managed: true };
    const refused = renderWithProviders(<SetupChecklist view={managed} />);
    expect(
      await screen.findByText('公司代理伺服器拒絕了帳號密碼，請聯絡管理員'),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '編輯代理伺服器' })).toBeNull();
    refused.unmount();

    // Before the company sets a proxy, there is nothing to say about one.
    const awaiting = {
      ...managed,
      instance: { ...managed.instance, proxyId: null },
      status: { ...managed.status, proxyHealth: 'unknown' as const },
    };
    const { container, unmount } = renderWithProviders(<SetupChecklist view={awaiting} />);
    await screen.findByRole('heading', { name: '正在為 Research 安裝 Claude Code' });
    expect(container).not.toHaveTextContent('代理');
    expect(screen.queryByRole('button', { name: /代理伺服器/ })).toBeNull();
    unmount();
  });

  it('shows how Claude Code’s download goes: size, speed, retries', async () => {
    const view = installing({
      kind: 'running',
      step: 'claudeCode',
      progress: { attempt: 2, bytes: 23_400_000, bytesPerSecond: 3_640_000 },
    });
    const { unmount } = renderWithProviders(<SetupChecklist view={view} />);
    const step = await screen.findByRole('listitem', { name: '下載並安裝 Claude Code，進行中' });
    expect(step).toHaveTextContent('已下載 23.4 MB');
    expect(step).toHaveTextContent('3.6 MB/秒');
    expect(step).toHaveTextContent('第 2 次嘗試');
    unmount();
  });

  it('shows in the account’s status while it runs', () => {
    const t = i18n.getFixedT('zh-TW');
    const context = {
      t,
      language: 'zh-TW',
      proxy: undefined,
      progress: undefined,
      now: Date.now(),
      duration: () => '',
      relative: () => '',
    } as const;
    const said = (view: InstanceView) => statusDetail(view, context)[0];
    const detail = (setup: SetupState) => said(installing(setup));
    expect(detail({ kind: 'running', step: 'system' })).toBe('正在安裝 Claude Code');
    expect(detail({ kind: 'failed', error: { code: 'internal', message: 'x' } })).toBe(
      'Claude Code 安裝失敗，稍後會重試',
    );
    expect(detail({ kind: 'done' })).not.toContain('Claude Code');

    const done = { kind: 'done' } as const;
    const error = { code: 'codex_not_installed', message: 'x' } as const;
    expect(said(installingCodex({ kind: 'running', step: 'system' }, { kind: 'waiting' }))).toBe(
      '正在安裝 Codex',
    );
    expect(said(installingCodex(done, { kind: 'installing' }))).toBe('正在安裝 Codex');
    expect(said(installingCodex(done, { kind: 'failed', error }))).toBe(
      'Codex 安裝失敗，稍後會重試',
    );
    expect(said(installingCodex(done, { kind: 'ready' }))).not.toContain('Codex');
  });
});
