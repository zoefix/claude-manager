import { usualProviders } from '@/features/proxies/testedFor';
import type { Provider, ProxyCheck, ProxyHealth, ProxyId } from '../types';
import type { MockInstance, MockProxy } from './fixtures';
import { checkWay, frontEntries, isBroken, noAnswer } from './proxyFronts';
import type { MockRuntime } from './runtime';

const UNKNOWN_EXIT: MockProxy['behavior'] = {
  exitIp: '203.0.113.7',
  country: 'JP',
  latencyMs: 84,
  reachable: true,
};

/** What the mock's lookup says about an exit; nothing where its country is not known either. */
function placeOf(country: string | null): ProxyCheck['location'] {
  if (!country) return null;
  return {
    country,
    countryCode: country,
    region: null,
    city: country === 'JP' ? 'Tokyo' : country === 'US' ? 'Los Angeles' : null,
    timezone: country === 'JP' ? 'Asia/Tokyo' : country === 'US' ? 'America/Los_Angeles' : null,
    source: 'Mock GeoIP',
  };
}

/** What a check for these agents finds: Claude goes by its own site, Codex by what others see. */
function foundAt(behavior: MockProxy['behavior'], providers: readonly Provider[]): ProxyCheck {
  const { latencyMs, others } = behavior;
  const isForClaude = providers.includes('claude');
  const { exitIp, country } = (!isForClaude && others) || behavior;
  const found = { exitIp, country, location: placeOf(country), latencyMs };
  return isForClaude && others ? { ...found, isSplit: true, othersIp: others.exitIp } : found;
}

function jitter(latency: number): number {
  return Math.max(4, Math.round(latency + (Math.random() - 0.5) * latency * 0.2));
}

/** Host names containing "offline" or "unreachable" never answer. */
export function isUnreachableHost(host: string): boolean {
  return /offline|unreachable/i.test(host);
}

/**
 * What a check through a saved proxy finds right now, for `providers` or the agents of the accounts
 * there, and through `frontId` in place of the proxy it goes through first; failures are thrown
 * like the daemon's.
 */
export function checkProxy(
  runtime: MockRuntime,
  proxyId: ProxyId,
  {
    providers = usualProviders(proxyId, runtime.state.instances),
    frontId = runtime.findUsableProxy(proxyId).proxy.frontId,
  }: { providers?: readonly Provider[]; frontId?: ProxyId | null } = {},
): ProxyCheck {
  const entry = runtime.findUsableProxy(proxyId);
  const { behavior, proxy } = entry;
  const isHidden = runtime.state.hiddenProxies.includes(entry);
  const fronts = frontEntries(runtime, { id: proxy.id, frontId });
  checkWay(runtime, proxy.name, fronts);
  if (!behavior.reachable) {
    // A hidden proxy's address stays out of messages, as the daemon keeps it out.
    noAnswer(runtime, proxy.name, isHidden ? 'the proxy' : proxy.host, proxy.detail, fronts);
  }
  if (entry.credentials?.password === 'wrong') {
    runtime.fail('proxy_auth_failed', 'the proxy rejected the credentials', {
      proxy: proxy.name,
    });
  }
  return foundAt({ ...behavior, latencyMs: jitter(behavior.latencyMs) }, providers);
}

/**
 * Checks settings that are not saved yet, by the proxy they would make. Unreachable host names
 * never answer and the password "wrong" is rejected, so every outcome can be tried in the mock.
 */
export function checkDraft(
  runtime: MockRuntime,
  { proxy, credentials }: MockProxy,
  providers: readonly Provider[] = usualProviders(null, runtime.state.instances),
): ProxyCheck {
  const fronts = frontEntries(runtime, proxy);
  checkWay(runtime, proxy.name, fronts);
  if (isUnreachableHost(proxy.host)) {
    noAnswer(runtime, proxy.name, proxy.host, proxy.detail, fronts);
  }
  if (credentials?.password === 'wrong') {
    runtime.fail('proxy_auth_failed', 'the proxy rejected the credentials', { proxy: proxy.name });
  }
  return foundAt(behaviorAt(runtime, proxy.host), providers);
}

/** What a proxy at `host` does: as a saved one there, or a stand-in. */
export function behaviorAt(runtime: MockRuntime, host: string): MockProxy['behavior'] {
  const known = runtime.state.proxies.find(
    (entry) => entry.proxy.host === host.trim().toLowerCase(),
  )?.behavior;
  return known ? { ...known, latencyMs: jitter(known.latencyMs) } : UNKNOWN_EXIT;
}

/** How a running account's connections through its proxy go. */
function healthOf(runtime: MockRuntime, entry: MockInstance): ProxyHealth {
  const { proxies, hiddenProxies } = runtime.state;
  const proxy = [...proxies, ...hiddenProxies].find(
    (candidate) => candidate.proxy.id === entry.instance.proxyId,
  );
  if (!proxy) return 'unknown';
  if (!proxy.behavior.reachable || frontEntries(runtime, proxy.proxy).some(isBroken)) return 'down';
  return proxy.credentials?.password === 'wrong' ? 'authFailed' : 'healthy';
}

/** Publishes how a running account's connections go, when that changed (`proxy.health`). */
export function reportProxyHealth(runtime: MockRuntime, entry: MockInstance): void {
  if (entry.status.state.kind !== 'running') return;
  const health = healthOf(runtime, entry);
  if (entry.status.proxyHealth === health) return;
  entry.status = { ...entry.status, proxyHealth: health };
  runtime.emit({
    event: 'proxy.health',
    data: { instance: entry.instance.id, proxy: entry.instance.proxyId, health },
  });
}
