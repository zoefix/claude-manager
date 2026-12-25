// Whose agent a row's conversation is with. The protocol leaves Claude unsaid (`provider.ts`), so
// whichever knows of another one is right: its tab, the account's list, or what closed it.
import { providerOf, type SaidProvider } from '@/features/claudeChat/provider';
import type { Provider } from '@/ipc/types';
import type { ConversationNode } from './sidebarTree';

type Known = Pick<ConversationNode, 'tab' | 'indexed' | 'provider'>;

/** As it was said, one this version does not know included: whom to name is `namedInList`'s to say. */
export function rowSaid({ tab, indexed, provider }: Known): SaidProvider {
  return tab?.provider ?? indexed?.provider ?? provider;
}

export function rowProvider(row: Known): Provider {
  return providerOf(rowSaid(row));
}
