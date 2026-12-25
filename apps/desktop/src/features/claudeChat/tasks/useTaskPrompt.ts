import type { ChatState, ToolChild } from '../chatModel';
import { useChatStore } from '../chatStore';
import { canDo } from '../provider';
import { field } from '../runs/commandWords';
import { useTabProvider } from '../tabProvider';
import type { BackgroundTask } from './taskModel';

/** The call that started task `id`: the conversation's, or that of the subagent it is under. */
function callOf({ items, tasks }: ChatState, id: string): ToolChild | undefined {
  const own = items.findLast((item) => item.kind === 'tool' && item.id === id);
  if (own?.kind === 'tool') return own;
  for (const { steps } of tasks) {
    const step = steps.find((one) => one.id === id);
    if (step) return step;
  }
  return undefined;
}

/**
 * What a subagent was told, for the panel: empty where nobody says, and where its agent's
 * subagents are told by their description alone.
 */
export function useTaskPrompt(tabId: string, task: BackgroundTask): string {
  const provider = useTabProvider(tabId);
  const isTold = task.kind === 'agent' && canDo(provider, 'pastSubagent');
  return useChatStore((state) => {
    const chat = isTold ? state.chats[tabId] : undefined;
    return chat ? field(callOf(chat, task.id)?.input, 'prompt').trim() : '';
  });
}
