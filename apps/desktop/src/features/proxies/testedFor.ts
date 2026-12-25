// Whose agents a test of a proxy is for. Each has its own say in whom to ask where the proxy comes
// out, and nobody else is asked (`crates/cm-daemon/src/region/claude.rs`).
import { PROVIDERS, providersOf } from '@/features/claudeChat/provider';
import type { InstanceView, Provider, ProxyId } from '@/ipc/types';

type Account = Pick<InstanceView, 'instance'>;

/**
 * Those the background service asks for when nobody says: the agents of the accounts that go
 * through the proxy; of all accounts while none does, as for settings that are not saved (`null`);
 * and what one gets that says nothing before there is any.
 */
export function usualProviders(
  proxyId: ProxyId | null,
  accounts: readonly Account[],
): readonly Provider[] {
  if (accounts.length === 0) return providersOf({});
  const there = accounts.filter(({ instance }) => proxyId !== null && instance.proxyId === proxyId);
  const asked = there.length > 0 ? there : accounts;
  const theirs = new Set(asked.flatMap(({ instance }) => providersOf(instance)));
  return PROVIDERS.filter((provider) => theirs.has(provider));
}

/** `providers`, to be said in a test for them; nothing where the usual one is for the same. */
export function saidInTest(
  providers: readonly Provider[],
  proxyId: ProxyId | null,
  accounts: readonly Account[],
): readonly Provider[] | undefined {
  const usual = usualProviders(proxyId, accounts);
  const isUsual =
    usual.length === providers.length && usual.every((each) => providers.includes(each));
  return isUsual ? undefined : providers;
}
