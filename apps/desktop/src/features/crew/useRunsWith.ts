import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useAccountModels } from '@/features/claudeChat/models/useModelRows';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useHostAgents } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { AgentOptions, ClaudeEngine, CrewTask, HostAgent, TeamMemberRef } from '@/ipc/types';
import { askedOf } from './model/cliModel';
import { type RunsWith, type RunsWithWords, runsWith, runsWithWords } from './model/runsWith';
import { accountOf, providerOfWorker } from './model/workers';

/**
 * A worker's agent on this computer, and the models it listed as far as they were read already:
 * a list never asks the agent for them.
 */
export function useAgentReading(worker: TeamMemberRef): {
  agent: HostAgent | undefined;
  options: AgentOptions | undefined;
} {
  const daemon = useDaemon();
  const { data: agents } = useHostAgents();
  const agent = 'agent' in worker ? agents?.find((each) => each.id === worker.agent) : undefined;
  const { kind, cli, program, codexHome } = askedOf(agent);
  const { data: options } = useQuery({
    queryKey: queryKeys.agentOptions(kind, cli, program, codexHome),
    queryFn: () =>
      daemon.call('team.agentOptions', { kind, cli, program, codexHome, refresh: false }),
    enabled: false,
  });
  return { agent, options };
}

/** The model, effort and speed a task works with, in words. `engine` is its card's own. */
export function useRunsWith(
  task: Pick<CrewTask, 'worker' | 'model' | 'effort' | 'tier'>,
  engine: ClaudeEngine | undefined,
): RunsWith & { words: RunsWithWords } {
  const { t } = useTranslation();
  const { agent, options } = useAgentReading(task.worker);
  const { worker, model } = task;
  const { rows } = useAccountModels(accountOf(worker), engine, {
    isEnabled: Boolean(model),
    provider: providerOfWorker(worker),
  });
  const runs = runsWith(task, agent, options, rows);
  return { ...runs, words: runsWithWords(runs, t) };
}
