import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it, vi } from 'vitest';
import { sampleInstance } from '@/test/fixtures';
import type { DaemonClient } from './client';
import { DaemonError } from './errors';
import {
  adoptReport,
  checkProxy,
  forgetProxyReport,
  liveHealthOf,
  type ProxyReport,
  type ProxyReports,
  proxyStatusOf,
  rememberReport,
  reportKey,
  runCheck,
} from './proxyChecks';
import { queryKeys } from './queryKeys';
import type { InstanceView, ProxyCheck, ProxyHealth } from './types';

const FOUND: ProxyCheck = { exitIp: '203.0.113.7', country: 'JP', latencyMs: 84, location: null };

/** A client whose `proxy.test` answers from `answers`, one per call. */
function fakeClient(answers: (() => Promise<ProxyCheck>)[]) {
  let calls = 0;
  const client = {
    call: (method: string) => {
      if (method !== 'proxy.test') throw new Error(`unexpected ${method}`);
      const answer = answers[Math.min(calls, answers.length - 1)];
      calls += 1;
      if (!answer) throw new Error('no answer');
      return answer();
    },
  } as unknown as DaemonClient;
  return { client, calls: () => calls };
}

const reports = (queries: QueryClient) =>
  queries.getQueryData<ProxyReports>(queryKeys.proxyReports) ?? {};

function withHealth(view: InstanceView, proxyHealth: ProxyHealth | undefined): InstanceView {
  return { ...view, status: { ...view.status, proxyHealth } };
}

const healthyTest: ProxyReport = {
  state: 'healthy',
  ...FOUND,
  checkedAt: '2026-10-14T10:00:00Z',
  error: null,
};

describe('proxy tests', () => {
  it('turns failures about the proxy into reports and throws the rest', async () => {
    const down = await runCheck(() =>
      Promise.reject(new DaemonError({ code: 'proxy_unreachable', message: 'refused' })),
    );
    expect(down.state).toBe('down');
    expect(down.error?.code).toBe('proxy_unreachable');
    const auth = await runCheck(() =>
      Promise.reject(new DaemonError({ code: 'proxy_auth_failed', message: 'no' })),
    );
    expect(auth.state).toBe('authFailed');
    for (const code of [
      'proxy_front_unreachable',
      'proxy_exit_unreachable',
      'proxy_exit_no_internet',
    ] as const) {
      const report = await runCheck(() =>
        Promise.reject(new DaemonError({ code, message: 'no answer' })),
      );
      expect(report.state, code).toBe('down');
      expect(report.error?.code).toBe(code);
    }
    await expect(
      runCheck(() => Promise.reject(new DaemonError({ code: 'disconnected', message: 'gone' }))),
    ).rejects.toBeInstanceOf(DaemonError);
  });

  it('tests again every time it is asked, and records the latest result', async () => {
    const queries = new QueryClient();
    const { client, calls } = fakeClient([
      () => Promise.resolve(FOUND),
      () => Promise.resolve({ ...FOUND, latencyMs: 90 }),
    ]);
    await checkProxy(client, queries, 'p1');
    expect(reports(queries).p1?.latencyMs).toBe(84);
    await checkProxy(client, queries, 'p1');
    expect(calls()).toBe(2);
    expect(reports(queries).p1?.latencyMs).toBe(90);
    expect(reports(queries).p1?.state).toBe('healthy');
  });

  it('asks the app’s own way when nobody asked, and remembers that a proxy splits', async () => {
    const queries = new QueryClient();
    const call = vi.fn().mockResolvedValue({ ...FOUND, isSplit: true });
    await checkProxy({ call } as unknown as DaemonClient, queries, 'p1', 'proxy.recheck');
    expect(call.mock.calls).toEqual([['proxy.recheck', { id: 'p1' }]]);
    const work = sampleInstance('work');
    expect(proxyStatusOf(work, reports(queries).p1).exit?.isSplit).toBe(true);
  });

  it('remembers the address that other sites see when Claude sees another', async () => {
    const found = { ...FOUND, othersIp: '203.0.113.8' };
    expect((await runCheck(() => Promise.resolve(found))).othersIp).toBe('203.0.113.8');
    expect((await runCheck(() => Promise.resolve(FOUND))).othersIp).toBeUndefined();
  });

  it('shares a test that is already under way', async () => {
    const queries = new QueryClient();
    const { client, calls } = fakeClient([() => Promise.resolve(FOUND)]);
    await Promise.all([checkProxy(client, queries, 'p1'), checkProxy(client, queries, 'p1')]);
    expect(calls()).toBe(1);
  });

  it('does not give a person who tests a proxy what the app is finding out by itself', async () => {
    const queries = new QueryClient();
    const call = vi.fn().mockResolvedValue(FOUND);
    const client = { call } as unknown as DaemonClient;
    await Promise.all([
      checkProxy(client, queries, 'p1', 'proxy.recheck'),
      checkProxy(client, queries, 'p1'),
    ]);
    expect(call.mock.calls.map(([method]) => method)).toEqual(['proxy.recheck', 'proxy.test']);
  });

  it('keeps a test for picked agents apart, until an account that has them is there', async () => {
    const queries = new QueryClient();
    const call = vi.fn().mockResolvedValue(FOUND);
    const client = { call } as unknown as DaemonClient;
    await Promise.all([
      checkProxy(client, queries, 'p1', 'proxy.recheck', ['codex']),
      checkProxy(client, queries, 'p1', 'proxy.recheck', ['claude', 'codex']),
    ]);
    expect(call.mock.calls).toEqual([
      ['proxy.recheck', { id: 'p1', providers: ['codex'] }],
      ['proxy.recheck', { id: 'p1', providers: ['claude', 'codex'] }],
    ]);
    expect(reports(queries).p1).toBeUndefined();

    rememberReport(queries, 'p1', { ...healthyTest, latencyMs: 7 }, ['codex']);
    adoptReport(queries, 'p1', ['claude']);
    expect(reports(queries).p1).toBeUndefined();
    adoptReport(queries, 'p1', ['codex']);
    expect(reports(queries).p1?.latencyMs).toBe(7);
  });

  it('forgets what was found for picked agents too, and nothing of another proxy', () => {
    const queries = new QueryClient();
    rememberReport(queries, 'p1', healthyTest);
    rememberReport(queries, 'p1', healthyTest, ['codex']);
    rememberReport(queries, 'p10', healthyTest);
    rememberReport(queries, 'p10', healthyTest, ['codex']);
    forgetProxyReport(queries, 'p1');
    expect(Object.keys(reports(queries))).toEqual(['p10', reportKey('p10', ['codex'])]);
  });

  it('keeps nothing for a proxy that changed while it was tested', async () => {
    const queries = new QueryClient();
    let finish: (check: ProxyCheck) => void = () => {};
    const { client } = fakeClient([
      () =>
        new Promise<ProxyCheck>((resolve) => {
          finish = resolve;
        }),
    ]);
    const checking = checkProxy(client, queries, 'p1');
    await Promise.resolve();
    forgetProxyReport(queries, 'p1');
    finish(FOUND);
    await expect(checking).resolves.toBeNull();
    expect(reports(queries).p1).toBeUndefined();
  });
});

describe('proxy status', () => {
  it('lets a running account’s own connections outrank the last test', () => {
    const work = sampleInstance('work');
    const failing = proxyStatusOf(withHealth(work, 'down'), healthyTest);
    expect(failing).toEqual({ state: 'down', exit: null });
    const fine = proxyStatusOf(withHealth(work, 'healthy'), healthyTest);
    expect(fine.state).toBe('healthy');
    expect(fine.exit?.exitIp).toBe('203.0.113.7');
  });

  it('falls back to the last test, and to nothing without one', () => {
    const research = withHealth(sampleInstance('research'), undefined);
    expect(proxyStatusOf(research, healthyTest).exit?.country).toBe('JP');
    expect(proxyStatusOf(research, undefined)).toEqual({ state: 'unknown', exit: null });
  });

  it('reports the worst health among the accounts using a proxy', () => {
    const work = sampleInstance('work');
    const personal = sampleInstance('personal');
    const proxyId = work.instance.proxyId ?? '';
    const sharing = { ...personal, instance: { ...personal.instance, proxyId } };
    expect(
      liveHealthOf(proxyId, [withHealth(work, 'healthy'), withHealth(sharing, 'authFailed')]),
    ).toBe('authFailed');
    expect(liveHealthOf(proxyId, [withHealth(work, undefined)])).toBe('unknown');
    expect(liveHealthOf('elsewhere', [withHealth(work, 'down')])).toBe('unknown');
  });
});
