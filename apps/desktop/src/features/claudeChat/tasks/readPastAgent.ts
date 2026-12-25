import { toApiError } from '@/ipc/errors';
import type { ErrorCode } from '@/ipc/types';
import { askSubagent } from '../viewer/daemonAsk';
import { type DaemonLink, readerOf } from '../viewer/daemonLink';
import { oneAtATime } from '../viewer/oneAtATime';
import { type AgentProblem, type PastAgent, pastAgentOf, putPastAgent } from './pastAgents';
import { isFinished } from './taskModel';

const PROBLEMS: Partial<Record<ErrorCode, AgentProblem>> = {
  instance_not_running: 'accountOff',
  codex_conversation_missing: 'gone',
};
const failed = (why: AgentProblem): PastAgent => ({ state: 'failed', why });

/** Each is a walk through the conversation's record, and the daemon waits only so long for one. */
const inTurn = oneAtATime<DaemonLink>();

async function answerFor(link: DaemonLink, item: string): Promise<PastAgent> {
  if (link.isOver) return failed('unread');
  try {
    const task = await askSubagent(link, item);
    return task ? { state: 'read', task } : failed('gone');
  } catch (error) {
    return failed(PROBLEMS[toApiError(error).code] ?? 'unread');
  }
}

/**
 * Reads what the subagent did that item `item` started, unless that is known or on its way. One
 * that could not be read, or that was still at work, is asked for anew.
 */
export function readPastAgent(tabId: string, item: string): void {
  const known = pastAgentOf(tabId, item);
  if (known?.state === 'reading') return;
  if (known?.state === 'read' && isFinished(known.task)) return;
  const link = readerOf(tabId);
  if (!link) {
    putPastAgent(tabId, item, failed('unread'));
    return;
  }
  const reading: PastAgent = { state: 'reading' };
  putPastAgent(tabId, item, reading);
  void inTurn(link, () => answerFor(link, item)).then((agent) => {
    // The tab may be gone by now, with all that was kept for it.
    if (pastAgentOf(tabId, item) === reading) putPastAgent(tabId, item, agent);
  });
}
