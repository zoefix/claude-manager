import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { saidInTest } from '@/features/proxies/testedFor';
import { useDaemon } from '@/ipc/DaemonProvider';
import { checkProxy, type ProxyReport, reportKey } from '@/ipc/proxyChecks';
import { useInstances, useProxyReports } from '@/ipc/queries';
import type { Provider, ProxyId } from '@/ipc/types';
import { environmentForNewAccount } from './proxyRegion';

/** Past this, a slow proxy holds nothing up; what its test finds later still counts. */
export const EXIT_TEST_LIMIT_MS = 20_000;

export interface ExitTest {
  /** True until the test is over, whatever it found. */
  isTesting: boolean;
  /** What the last test said of the proxy for these agents, and for no others. */
  report: ProxyReport | undefined;
}

/**
 * Tests a proxy for the agents of an account that is about to be made, once for each choice while
 * the caller is shown: where its exit's place is not known yet, or not well enough to tell its
 * time zone.
 */
export function useExitTest(
  proxyId: ProxyId | null,
  providers: readonly Provider[],
  isWanted: boolean,
): ExitTest {
  const client = useDaemon();
  const queries = useQueryClient();
  const { data: accounts } = useInstances();
  const reports = useProxyReports();
  const [tested, setTested] = useState<ReadonlySet<string>>(new Set());
  // The usual test of the proxy, wherever that is for the same agents.
  const said = saidInTest(providers, proxyId, accounts ?? []);
  const key = proxyId && reportKey(proxyId, said);
  const report = key ? (reports[key] ?? reports[reportKey(proxyId, providers)]) : undefined;
  const isKnown = environmentForNewAccount(report).gap === null;
  const target = isWanted && key && !isKnown && !tested.has(key) ? key : null;
  const isReady = accounts !== undefined;

  useEffect(() => {
    if (!target || !proxyId || !isReady) return;
    const finish = () => setTested((done) => new Set(done).add(target));
    const limit = window.setTimeout(finish, EXIT_TEST_LIMIT_MS);
    // Not asked for by the person: why it failed shows where proxies are tested.
    checkProxy(client, queries, proxyId, 'proxy.recheck', said)
      .catch(() => null)
      .finally(finish);
    return () => window.clearTimeout(limit);
  }, [client, queries, proxyId, said, target, isReady]);

  return { isTesting: target !== null, report };
}
