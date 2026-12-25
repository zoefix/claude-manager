import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import type { Provider } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { namedInLimits, providerName } from '../provider';
import { useTabProvider } from '../tabProvider';
import { useNow } from '../useNow';
import { isWindow, limitSpan, type UsageLimit } from './limitModel';

const LOOK_AGAIN_MS = 15_000;

/**
 * Whether the limit has room again. It looks every so often until then: a timer set for the time
 * itself would come late after the computer slept.
 */
export function useHasReset(limit: UsageLimit | null): boolean {
  const at = limit?.resetsAt ?? null;
  const isAhead = at !== null && at > Date.now();
  useNow(isAhead, LOOK_AGAIN_MS);
  return at !== null && !isAhead;
}

/** Whom the tab's sentences on limits name; null where nobody else could be meant. */
function useLimitOwner(tabId: string | undefined): Provider | null {
  const provider = useTabProvider(tabId);
  const slot = useTerminalStore((state) =>
    tabId === undefined ? undefined : state.tabs[tabId]?.slot,
  );
  const account = useInstanceBySlot(slot ?? -1)?.instance;
  return namedInLimits(account ?? {}, provider);
}

/**
 * Which limit is used up and, when known, until when: 「5 小時額度用完了，上午11:00 恢復」, 「Codex 的
 * 每週額度用完了」. Where it may be none of the agent's windows, only that the agent does not work.
 */
export function useLimitWords(limit: UsageLimit | null, tabId: string | undefined): string {
  const { t } = useTranslation();
  const format = useFormat();
  const provider = useTabProvider(tabId);
  const owner = useLimitOwner(tabId);
  if (!limit) return '';
  if (!isWindow(limit, provider)) return t('chat.limit.stopped', { name: providerName(provider) });
  const span = limitSpan(limit.window);
  const used = owner
    ? t(`chat.limit.named.${span}`, { name: providerName(owner) })
    : t(`chat.limit.used.${span}`);
  if (limit.resetsAt === null) return used;
  return t('chat.limit.until', { used, time: format.clock(limit.resetsAt) });
}
