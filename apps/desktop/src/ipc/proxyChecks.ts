import { isCancelledError, type QueryClient } from '@tanstack/react-query';
import type { DaemonClient } from './client';
import { toApiError } from './errors';
import { queryKeys } from './queryKeys';
import type {
  ApiError,
  ErrorCode,
  InstanceView,
  Provider,
  ProxyCheck,
  ProxyHealth,
  ProxyId,
  Timestamp,
} from './types';

// Two sources tell how a proxy is doing. While an account runs, the daemon reports how its
// connections go (`InstanceStatus.proxyHealth`, `proxy.health` events). The exit address
// and latency come only from a test: one the person asks for (`proxy.test`), or the app's own
// (`proxy.recheck`), such as the one that keeps a running account's latency fresh. The daemon
// keeps no history of those, so the interface remembers the last one of each proxy until it
// quits.

/** The last test of a proxy. */
export interface ProxyReport {
  state: ProxyHealth;
  exitIp: string | null;
  /** ISO 3166-1 alpha-2 code of the exit address. */
  country: string | null;
  location?: ProxyCheck['location'];
  /** Other sites see the proxy in another country than Claude, whose exit this is. */
  isSplit?: boolean;
  /** The address other sites see, when Claude sees another one of the same way out. */
  othersIp?: string;
  latencyMs: number | null;
  checkedAt: Timestamp | null;
  /** Why the test failed, when it did. */
  error: ApiError | null;
}

/** By `reportKey`. */
export type ProxyReports = Record<string, ProxyReport>;

/**
 * Where the last test of a proxy is kept, by its id. One for `providers` somebody picks, whatever
 * the accounts there have, may tell another exit than theirs: it is kept apart, for who asked.
 */
export function reportKey(id: ProxyId, providers?: readonly Provider[]): string {
  return providers ? [id, ...providers].join(' ') : id;
}

/** What to show about an account's way out. */
export interface ProxyStatus {
  state: ProxyHealth;
  /** Where the last test came out, unless the proxy is failing now. */
  exit: Omit<ProxyReport, 'state' | 'error'> | null;
}

/**
 * The account's own connections decide while it runs and has used its proxy; otherwise the
 * last test of the proxy does.
 */
export function proxyStatusOf(view: InstanceView, report: ProxyReport | undefined): ProxyStatus {
  const live = view.status.proxyHealth;
  const state = live && live !== 'unknown' ? live : (report?.state ?? 'unknown');
  const exit = report?.state === 'healthy' && !isFailing(state) ? report : null;
  return { state, exit };
}

const SEVERITY: Record<ProxyHealth, number> = {
  unknown: 0,
  healthy: 1,
  degraded: 2,
  down: 3,
  authFailed: 4,
};

/** How a proxy does for the accounts using it: the worst any of them reports. */
export function liveHealthOf(proxyId: ProxyId, views: readonly InstanceView[]): ProxyHealth {
  let worst: ProxyHealth = 'unknown';
  for (const view of views) {
    const health = view.status.proxyHealth;
    if (view.instance.proxyId === proxyId && health && SEVERITY[health] > SEVERITY[worst]) {
      worst = health;
    }
  }
  return worst;
}

/** Records a test, so every view shows the same result, but for one of picked `providers`. */
export function rememberReport(
  queries: QueryClient,
  id: ProxyId,
  report: ProxyReport,
  providers?: readonly Provider[],
): void {
  queries.setQueryData<ProxyReports>(queryKeys.proxyReports, (reports) => ({
    ...reports,
    [reportKey(id, providers)]: report,
  }));
}

/** What was found for `providers` is said of the proxy: an account that has them goes through it. */
export function adoptReport(
  queries: QueryClient,
  id: ProxyId,
  providers: readonly Provider[],
): void {
  const reports = queries.getQueryData<ProxyReports>(queryKeys.proxyReports);
  const report = reports?.[reportKey(id, providers)];
  if (report) rememberReport(queries, id, report);
}

/** Failures that say something about the proxy, rather than about asking. */
const FAILURES: Partial<Record<ErrorCode, ProxyHealth>> = {
  proxy_unreachable: 'down',
  proxy_timeout: 'down',
  proxy_rejected: 'down',
  proxy_auth_failed: 'authFailed',
  proxy_front_unreachable: 'down',
  proxy_exit_unreachable: 'down',
  proxy_exit_no_internet: 'down',
};

export function isFailing(state: ProxyHealth | undefined): boolean {
  return state === 'down' || state === 'authFailed';
}

/**
 * Runs a check. A failure that is about the proxy becomes a report; any other (a lost
 * connection, invalid settings) is thrown.
 */
export async function runCheck(check: () => Promise<ProxyCheck>): Promise<ProxyReport> {
  try {
    const found = await check();
    return {
      state: 'healthy',
      exitIp: found.exitIp,
      country: found.country,
      location: found.location ?? null,
      isSplit: found.isSplit,
      othersIp: found.othersIp,
      latencyMs: found.latencyMs,
      checkedAt: new Date().toISOString(),
      error: null,
    };
  } catch (error) {
    const apiError = toApiError(error);
    const state = FAILURES[apiError.code];
    if (!state) throw error;
    return {
      state,
      exitIp: null,
      country: null,
      latencyMs: null,
      checkedAt: new Date().toISOString(),
      error: apiError,
    };
  }
}

/**
 * Tests a saved proxy and records the result; a test of the same kind already under way is shared.
 * One nobody asked for is a `proxy.recheck`, which tells a person who asks less than their own.
 * That one can be for `providers` somebody picks; else it is for those of the accounts there.
 * Null when the proxy changed or went away while it was tested.
 */
export async function checkProxy(
  client: DaemonClient,
  queries: QueryClient,
  id: ProxyId,
  method: 'proxy.test' | 'proxy.recheck' = 'proxy.test',
  providers?: readonly Provider[],
): Promise<ProxyReport | null> {
  const queryKey = [...queryKeys.proxyCheck(id), method, ...(providers ?? [])];
  const params = { id, ...(providers && { providers: [...providers] }) };
  try {
    await queries.fetchQuery({
      queryKey,
      queryFn: () => runCheck(() => client.call(method, params)),
      staleTime: 0,
      retry: false,
    });
  } catch (error) {
    if (isCancelledError(error)) return null;
    throw error;
  }
  const report = queries.getQueryData<ProxyReport>(queryKey);
  if (!report) return null;
  rememberReport(queries, id, report, providers);
  return report;
}

/** Forgets what was found about a proxy whose settings changed or that is gone. */
export function forgetProxyReport(queries: QueryClient, id: ProxyId): void {
  queries.removeQueries({ queryKey: queryKeys.proxyCheck(id) });
  queries.setQueryData<ProxyReports>(queryKeys.proxyReports, (reports) => {
    const all = Object.entries(reports ?? {});
    const kept = all.filter(([key]) => key.split(' ')[0] !== id);
    return kept.length < all.length ? Object.fromEntries(kept) : reports;
  });
}
