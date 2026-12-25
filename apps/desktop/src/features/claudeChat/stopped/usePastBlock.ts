import { useChatStore } from '../chatStore';
import { type PastBlock, pastBlockOf } from '../viewer/pastBlock';

export function usePastBlock(tabId: string): PastBlock | null {
  return useChatStore((state) => pastBlockOf(state.viewers[tabId]?.viewer));
}
