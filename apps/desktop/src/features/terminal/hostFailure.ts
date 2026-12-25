// Why the daemon could not start a tab's conversation, as the tab's host tells it.
import type { ApiError, ChatHost } from '@/ipc/types';

/**
 * What the conversation was refused for, as when its account does not come up. A start that was
 * called off is none; nor is an account still on its way down, whose error offers to stop every
 * account.
 */
export function failureOf(host: ChatHost | null): ApiError | null {
  const state = host?.bridge?.state;
  if (state?.kind !== 'failed') return null;
  const { code } = state.error;
  return code === 'cancelled' || code === 'busy' ? null : state.error;
}
