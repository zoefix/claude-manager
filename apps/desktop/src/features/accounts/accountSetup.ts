// An account's first-time setup: what its Linux needs, then the program of the agent it goes by,
// without which the account is of no use yet. Another agent beside that one comes in its own time.
import { defaultProvider, type ProvidersOfAccount } from '@/features/claudeChat/provider';
import type { ApiError, InstanceStatus, Provider } from '@/ipc/types';

interface Left {
  /** Why the last try went wrong; there is another one later. */
  error: ApiError | null;
  /** How much of the agent's program is in, where nothing more is known of its download. */
  percent?: number;
}

export interface AccountSetup extends Left {
  /** Whose program it ends with. */
  provider: Provider;
}

function linuxLeft({ setup }: InstanceStatus): Left | null {
  if (!setup || setup.kind === 'done') return null;
  return { error: setup.kind === 'failed' ? setup.error : null };
}

function codexLeft({ codex }: InstanceStatus): Left | null {
  switch (codex?.setup.kind) {
    case 'waiting':
      return { error: null };
    case 'installing':
      return { error: null, percent: codex.setup.percent };
    case 'failed':
      // Else it is there, and only its service did not start.
      return codex.setup.error.code === 'codex_not_installed' ? { error: codex.setup.error } : null;
    default:
      return null;
  }
}

const LEFT: Record<Provider, (status: InstanceStatus) => Left | null> = {
  // Claude Code is the last of the steps Linux tells of.
  claude: linuxLeft,
  codex: (status) => linuxLeft(status) ?? codexLeft(status),
};

/** What is left of it; null once all is there. */
export function accountSetup(
  account: ProvidersOfAccount,
  status: InstanceStatus,
): AccountSetup | null {
  const provider = defaultProvider(account);
  const left = LEFT[provider](status);
  return left && { provider, ...left };
}
