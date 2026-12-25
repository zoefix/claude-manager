// What a chat tab waits for while whose agent it is with is put into the account's Linux: the
// account's first-time setup has a checklist of its own (`SetupChecklist`), and an agent that comes
// beside another is said in the line the tab shows while it connects. And why it will not start
// there at all.
import type { TFunction } from 'i18next';
import { accountSetup } from '@/features/accounts/accountSetup';
import {
  hasTerminal,
  type ProvidersOfAccount,
  providerName,
  providerOf,
} from '@/features/claudeChat/provider';
import type { ApiError, InstanceStatus, Provider } from '@/ipc/types';
import type { TerminalTab } from './terminalStore';

interface Install {
  /** Still on its way: every conversation with that agent waits for it. */
  isComing(status: InstanceStatus): boolean;
  /** Why it does not start, whichever conversation asks for it. */
  troubleIn(status: InstanceStatus): ApiError | null;
}

const INSTALLS: Record<Provider, Install> = {
  claude: {
    isComing: ({ setup }) => setup !== undefined && setup.kind !== 'done',
    // One that went wrong is tried again by itself, and is still on its way until then.
    troubleIn: () => null,
  },
  codex: {
    isComing: ({ codex }) => codex?.setup.kind === 'waiting' || codex?.setup.kind === 'installing',
    troubleIn: ({ codex }) => (codex?.setup.kind === 'failed' ? codex.setup.error : null),
  },
};

/** Whether the account still gets the program of `agent`, which each conversation with it needs. */
export function isAgentComing(agent: Provider, status: InstanceStatus): boolean {
  return INSTALLS[agent].isComing(status);
}

/** Why no conversation with `agent` starts in the account; null as long as one may. */
export function agentTrouble(agent: Provider, status: InstanceStatus): ApiError | null {
  return INSTALLS[agent].troubleIn(status);
}

/** Whether the tab waits for the setup that ends with its own agent: shells open right away. */
export function waitsForSetup(
  { kind, provider }: Pick<TerminalTab, 'kind' | 'provider'>,
  account: ProvidersOfAccount,
  status: InstanceStatus,
): boolean {
  if (kind !== 'claude' || status.state.kind !== 'running') return false;
  return accountSetup(account, status)?.provider === providerOf(provider);
}

/** How far the install the tab waits for is, in words; null when it waits for none. */
export function installingWords(
  t: TFunction,
  { provider, continues }: Pick<TerminalTab, 'provider' | 'continues'>,
  { codex }: InstanceStatus,
): string | null {
  const agent = continues ? continues.provider : provider;
  if (hasTerminal(agent) || codex?.setup.kind !== 'installing') return null;
  const { percent } = codex.setup;
  const name = providerName(agent);
  return percent === undefined
    ? t('codex.chat.installing', { name })
    : t('codex.chat.installingPercent', { name, percent });
}
