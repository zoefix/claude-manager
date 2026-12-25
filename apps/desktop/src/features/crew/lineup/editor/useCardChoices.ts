import { useAccountModels } from '@/features/claudeChat/models/useModelRows';
import { useAgentOptions, useHostAgents } from '@/ipc/queries';
import type { AgentOptions, CrewMember, HostAgent } from '@/ipc/types';
import { askedOf, listsModels } from '../../model/cliModel';
import { accountOf, providerOfWorker } from '../../model/workers';
import { type Choices, choicesOf } from '../model/choices';

/**
 * What a card may choose: as its account's Claude Code with its engine, its account's Codex or its
 * agent says.
 */
export function useCardChoices({ worker, engine }: Pick<CrewMember, 'worker' | 'engine'>): {
  choices: Choices;
  agent: HostAgent | undefined;
  options: AgentOptions | undefined;
  /** Asks the agent for its models again. */
  refresh: () => Promise<void>;
  isRefreshing: boolean;
} {
  const { data: agents } = useHostAgents();
  const agent = 'agent' in worker ? agents?.find((each) => each.id === worker.agent) : undefined;
  const options = useAgentOptions(askedOf(agent), listsModels(agent));
  const account = useAccountModels(accountOf(worker), engine, {
    provider: providerOfWorker(worker),
  });
  return {
    choices: choicesOf(worker, agent, options, account),
    agent,
    options: options.data,
    refresh: options.refresh,
    isRefreshing: options.isRefreshing,
  };
}
