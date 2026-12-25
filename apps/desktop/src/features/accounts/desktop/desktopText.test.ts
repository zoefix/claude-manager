import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { DesktopStatus } from '@/ipc/desktopApp';
import type { InstanceView } from '@/ipc/types';
import { formatBytes } from '@/lib/format';
import { codexAlone, codexBeside, sampleInstance } from '@/test/fixtures';
import { T7, unplugged } from '../disk/missingDiskTestKit';
import {
  desktopHasNotice,
  desktopIsDisabled,
  desktopNeedsSeatSignIn,
  desktopShowsListTip,
  desktopStatusText,
} from './desktopText';

const t = i18n.getFixedT('zh-TW');
const bytes = (count: number) => formatBytes(count, 'zh-Hant-TW');
const text = (status: Omit<DesktopStatus, 'instance'> | null) => {
  const parts = desktopStatusText(status && { instance: 'a', ...status }, t, bytes);
  return parts && (parts.amount ? `${parts.label} · ${parts.amount}` : parts.label);
};

function viewIn(state: InstanceView['status']['state']): InstanceView {
  const view = sampleInstance('work');
  return { ...view, status: { ...view.status, state } };
}

const ready = { canStart: true, desktop: { supported: true, busy: false } };

describe('the Claude Desktop line', () => {
  it('says what is on its way, in short', () => {
    expect(text({ phase: 'starting', bootPhase: 'checkingProxy' })).toBe('正在啟動沙箱…');
    expect(text({ phase: 'installing' })).toBe('正在安裝桌面版…');
    expect(text({ phase: 'installing', received: 0, total: 184_000_000 })).toBe('正在安裝桌面版…');
    expect(text({ phase: 'opening' })).toBe('正在開啟桌面版…');
  });

  it('counts the download, with its size once known', () => {
    expect(text({ phase: 'installing', received: 42_000_000, total: 184_000_000 })).toBe(
      '正在安裝桌面版 · 42 MB／184 MB',
    );
    expect(text({ phase: 'installing', received: 42_000_000 })).toBe(
      '正在安裝桌面版 · 已下載 42 MB',
    );
    // A total smaller than what arrived is wrong; the count alone stays true.
    expect(text({ phase: 'installing', received: 42_000_000, total: 1_000 })).toBe(
      '正在安裝桌面版 · 已下載 42 MB',
    );
  });

  it('stays quiet once the windows are up, closed, or failed', () => {
    expect(text(null)).toBeNull();
    expect(text({ phase: 'running' })).toBeNull();
    expect(text({ phase: 'closed' })).toBeNull();
    expect(text({ phase: 'failed', error: { code: 'internal', message: 'x' } })).toBeNull();
  });

  it('keeps every status line within 20 characters in Chinese and Japanese', () => {
    for (const language of ['zh-TW', 'zh-CN', 'ja'] as const) {
      const fixed = i18n.getFixedT(language);
      for (const key of ['starting', 'installing', 'installingLabel', 'opening'] as const) {
        expect([...fixed(`desktopApp.states.${key}`)].length, `${language} ${key}`).toBeLessThan(
          21,
        );
      }
    }
  });
});

describe('the Claude Desktop notice', () => {
  const failed = (code: 'internal' | 'proxy_timeout' | 'disk_missing'): DesktopStatus => ({
    instance: 'a',
    phase: 'failed',
    error: { code, message: code },
  });

  it('explains a failure', () => {
    expect(desktopHasNotice(failed('internal'), viewIn({ kind: 'running' }))).toBe(true);
    expect(desktopHasNotice(null, viewIn({ kind: 'running' }))).toBe(false);
    expect(desktopHasNotice({ instance: 'a', phase: 'running' }, viewIn({ kind: 'running' }))).toBe(
      false,
    );
  });

  it('leaves it to the account when the account failed to start for the same reason', () => {
    const error = { code: 'proxy_timeout' as const, message: 'proxy_timeout' };
    expect(desktopHasNotice(failed('proxy_timeout'), viewIn({ kind: 'failed', error }))).toBe(
      false,
    );
    expect(desktopHasNotice(failed('internal'), viewIn({ kind: 'failed', error }))).toBe(true);
  });

  it('is over once the account has no Claude', () => {
    const view = viewIn({ kind: 'running' });
    expect(desktopHasNotice(failed('internal'), codexBeside(view))).toBe(true);
    expect(desktopHasNotice(failed('internal'), codexAlone(view))).toBe(false);
  });

  it('leaves a missing disk to the account’s own notice', () => {
    expect(desktopHasNotice(failed('disk_missing'), unplugged())).toBe(false);
    expect(desktopHasNotice(failed('internal'), unplugged())).toBe(true);
  });
});

describe('opening Claude Desktop', () => {
  it('works while the account runs, starts, or could start', () => {
    expect(desktopIsDisabled(viewIn({ kind: 'running' }), ready)).toBe(false);
    expect(desktopIsDisabled(viewIn({ kind: 'starting', phase: 'checkingProxy' }), ready)).toBe(
      false,
    );
    expect(desktopIsDisabled(viewIn({ kind: 'stopped' }), ready)).toBe(false);
  });

  it('waits while the account stops or is deleted, and while it is on its way', () => {
    expect(desktopIsDisabled(viewIn({ kind: 'stopping' }), ready)).toBe(true);
    expect(desktopIsDisabled(viewIn({ kind: 'deleting' }), ready)).toBe(true);
    const moving = viewIn({ kind: 'moving', to: T7, stage: 'copying', stages: ['copying'] });
    expect(desktopIsDisabled(moving, ready)).toBe(true);
    const busy = { ...ready, desktop: { supported: true, busy: true } };
    expect(desktopIsDisabled(viewIn({ kind: 'running' }), busy)).toBe(true);
  });

  it('is off in an account with Codex alone, which has no desktop app', () => {
    expect(desktopIsDisabled(codexAlone(viewIn({ kind: 'running' })), ready)).toBe(true);
    expect(desktopIsDisabled(codexBeside(viewIn({ kind: 'running' })), ready)).toBe(false);
  });

  it('is off where it cannot work: an unsupported computer, or an account that cannot start', () => {
    const unsupported = { ...ready, desktop: { supported: false, busy: false } };
    expect(desktopIsDisabled(viewIn({ kind: 'running' }), unsupported)).toBe(true);
    const blocked = { ...ready, canStart: false };
    expect(desktopIsDisabled(viewIn({ kind: 'stopped' }), blocked)).toBe(true);
    expect(desktopIsDisabled(viewIn({ kind: 'running' }), blocked)).toBe(false);
  });
});

describe('the tip on listing conversations from elsewhere', () => {
  it('shows while Claude Desktop’s windows are up, until the person closes it', () => {
    const running: DesktopStatus = { instance: 'a', phase: 'running' };
    expect(desktopShowsListTip(running, false)).toBe(true);
    expect(desktopShowsListTip(running, true)).toBe(false);
    expect(desktopShowsListTip({ instance: 'a', phase: 'opening' }, false)).toBe(false);
    expect(desktopShowsListTip(null, false)).toBe(false);
  });
});

describe('the reminder to sign the terminal in to the company seat', () => {
  const company = (status: Partial<InstanceView['status']> = {}): InstanceView => {
    const view = sampleInstance('work');
    return {
      ...view,
      managed: true,
      status: { ...view.status, signedInAs: null, monitored: undefined, ...status },
    };
  };
  const at = (phase: DesktopStatus['phase']): DesktopStatus => ({ instance: 'a', phase });

  it('shows while Claude Desktop opens or runs on a company account off its seat', () => {
    for (const phase of ['starting', 'installing', 'opening', 'running'] as const) {
      expect(desktopNeedsSeatSignIn(company(), at(phase), false)).toBe(true);
    }
    // Signed in to another account in the terminal: still off the seat.
    expect(
      desktopNeedsSeatSignIn(company({ signedInAs: 'me@home.example' }), at('running'), false),
    ).toBe(true);
  });

  it('stays away on the seat, on other accounts, without Claude Desktop, and once closed', () => {
    const running = at('running');
    expect(desktopNeedsSeatSignIn(company({ monitored: true }), running, false)).toBe(false);
    // Signed in to the seat in Claude Desktop alone.
    const fromDesktop = { signedInAs: 'me@example.com', signedInFromDesktop: true };
    expect(
      desktopNeedsSeatSignIn(company({ ...fromDesktop, monitored: true }), running, false),
    ).toBe(false);
    expect(desktopNeedsSeatSignIn(company(fromDesktop), running, false)).toBe(true);
    expect(desktopNeedsSeatSignIn({ ...company(), managed: false }, running, false)).toBe(false);
    expect(desktopNeedsSeatSignIn(company(), null, false)).toBe(false);
    expect(desktopNeedsSeatSignIn(company(), at('closed'), false)).toBe(false);
    expect(desktopNeedsSeatSignIn(company(), at('failed'), false)).toBe(false);
    expect(desktopNeedsSeatSignIn(company(), running, true)).toBe(false);
  });

  it('leaves an ended sign-in to its own notice', () => {
    expect(desktopNeedsSeatSignIn(company({ signInEnded: true }), at('running'), false)).toBe(
      false,
    );
  });
});
