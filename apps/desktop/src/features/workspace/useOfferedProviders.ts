import { providersOf } from '@/features/claudeChat/provider';
import { useCodexSupport } from '@/features/codexAccount/useCodexSupport';
import type { InstanceView, Provider } from '@/ipc/types';

/**
 * Whom a new conversation in the account can be with, always in the same order. Until the background
 * service says that it runs all of them, only `usual`, whom it would be with anyway.
 */
export function useOfferedProviders(view: InstanceView, usual: Provider): readonly Provider[] {
  return useCodexSupport() ? providersOf(view.instance) : [usual];
}
