// The models the daemon offers an account for a conversation with one agent, as it last read them.
import type { ModelChoice } from '@/gen/proto';
import type { DaemonClient } from '@/ipc/client';
import type { ClaudeEngine } from '@/ipc/types';
import { modelRows, rowOf } from '../modelCatalog';
import { modelsMethod, type SaidProvider } from '../provider';

export interface OfferedModels {
  models: ModelChoice[];
  /** The one a conversation starts on when nobody picks. */
  defaultModel?: string;
}

export function askModels(
  client: Pick<DaemonClient, 'call'>,
  {
    provider,
    instance,
    engine,
  }: { provider: SaidProvider; instance: string; engine?: ClaudeEngine },
): Promise<OfferedModels> {
  const method = modelsMethod(provider);
  if (method === 'codex.models') return client.call(method, { instance });
  return client.call(method, { instance, ...(engine ? { engine } : {}) });
}

/** Whether the account still offers `model`; not where nobody can say. */
export async function isOffered(
  client: Pick<DaemonClient, 'call'>,
  account: { provider: SaidProvider; instance: string },
  model: string,
): Promise<boolean> {
  try {
    const { models } = await askModels(client, account);
    return rowOf(model, modelRows(models)) !== undefined;
  } catch {
    return false;
  }
}
