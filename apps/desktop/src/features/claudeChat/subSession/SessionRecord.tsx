import { ChevronRight, CornerDownRight } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { showInList } from '@/features/workspace/currentFolder';
import type { Provider } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { useChatStore } from '../chatStore';
import { ChatButton } from '../kit/ChatButton';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM, ICON_XS } from '../kit/icons';
import type { RequestItem } from '../PermissionCard';
import { providerName } from '../provider';
import { TabActivityMark } from '../TabActivityMark';
import { useTabActivity } from '../tabActivity';
import { useTabProvider } from '../tabProvider';
import styles from './SessionCard.module.css';
import { SignInWay } from './SignInWay';
import { sessionTabOf } from './subSessionIds';
import { otherAgent, type StartAsk, startAskOf } from './subSessionModel';
import { useIsAdopting, useSubSessionStore } from './subSessionStore';
import { WithAgent } from './WithAgent';

/** Stands where a name goes while its sentence is translated. No translation contains it. */
export const SLOT = '\uE000';

/** The sentence with `name`, set apart, where `SLOT` stands. */
export function named(phrase: string, name: string): ReactNode {
  const at = phrase.indexOf(SLOT);
  if (at < 0) return phrase;
  return (
    <>
      {phrase.slice(0, at)}
      <span className={styles.recordName}>{name}</span>
      {phrase.slice(at + SLOT.length)}
    </>
  );
}

/** Shows a sub-session, unfolding the list down to it. */
export function openSubSession(tabId: string): void {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (tab) showInList(tab.slot, tabId);
}

/** The open tab of the account in `slot` that holds `session`, as the stores now say. */
export function useSessionTab(slot: number | undefined, session: string | null): string | null {
  const find = () => (slot === undefined || session === null ? null : sessionTabOf(slot, session));
  // Each store's change may move it: a tab opened or closed, a session said, a link kept.
  useTerminalStore(find);
  useChatStore(find);
  useSubSessionStore(find);
  return find();
}

function ChildState({ child, title }: { child: string; title: string }) {
  const { t } = useTranslation();
  const activity = useTabActivity(child);
  return (
    <>
      {activity && <TabActivityMark activity={activity} />}
      <ChatButton
        size="small"
        variant="ghost"
        aria-label={t('subSession.record.openLabel', { title })}
        onPress={() => openSubSession(child)}
      >
        {t('subSession.record.open')}
        <ChevronRight {...ICON_XS} />
      </ChatButton>
    </>
  );
}

/** The open tab of the sub-session `session` that `tabId`'s conversation started. */
function useChildTab(tabId: string, session: string | null): string | null {
  return useSessionTab(
    useTerminalStore((state) => state.tabs[tabId]?.slot),
    session,
  );
}

/** How a started sub-session stands: its tab, closed, or nothing while its tab is opening. */
function StartedEnd({ tabId, session, title }: { tabId: string; session: string; title: string }) {
  const { t } = useTranslation();
  const child = useChildTab(tabId, session);
  const isOpening = useIsAdopting(session);
  if (child) {
    return (
      <span className={styles.recordEnd}>
        <ChildState child={child} title={title} />
      </span>
    );
  }
  if (isOpening) return null;
  return (
    <span className={styles.recordEnd}>
      <span className={styles.closed}>{t('subSession.record.closed')}</span>
    </span>
  );
}

/**
 * Why one that `own` asked for did not start, in a sentence; null where the card says no reason
 * this app has words for.
 */
function useWhyNot(own: Provider, ask: StartAsk | null): string | null {
  const { t } = useTranslation();
  const format = useFormat();
  if (!ask?.refusal || ask.refusal === 'unknown') return null;
  const agent = providerName(ask.provider ?? own);
  if (ask.refusal === 'nearLimit' && ask.resetsAt) {
    return t('subSession.record.nearLimitUntil', { agent, time: format.clock(ask.resetsAt) });
  }
  const asker = providerName(own);
  return t(`subSession.record.reason.${ask.refusal}`, { limit: ask.limit, agent, asker });
}

/**
 * What keeps the sub-session from beginning: a question in its terminal, or something there that
 * nobody could read; null where nothing does.
 */
function useHold(tabId: string, session: string | null): 'waiting' | 'stuck' | null {
  const child = useChildTab(tabId, session);
  return useChatStore((state) => {
    const prompt = state.chats[child ?? '']?.startPrompt;
    if (!prompt) return null;
    return prompt.title ? 'waiting' : 'stuck';
  });
}

/** How a start came out, as its card says it; `starting` while that takes. */
function outcomeOf(item: RequestItem, ask: StartAsk | null) {
  if (item.state === 'denied') return ask?.refusal ? 'refused' : 'skipped';
  return ask && !ask.session ? 'starting' : 'started';
}

/**
 * The line a start card leaves: being started, started (with the sub-session's state), skipped, or
 * refused.
 */
export function SessionRecord({ tabId, item }: { tabId: string; item: RequestItem }) {
  const { t } = useTranslation();
  const own = useTabProvider(tabId);
  const ask = startAskOf(item.input);
  const why = useWhyNot(own, ask);
  const hold = useHold(tabId, ask?.session ?? null);
  if (item.state !== 'allowed' && item.state !== 'denied') return null;
  const title = ask?.title ?? '';
  const state = outcomeOf(item, ask);
  const held = state === 'started' ? hold : null;
  const said = held ? 'waiting' : state;
  const other = otherAgent(ask?.provider, own);
  return (
    <div className={styles.record} data-state={said}>
      <CornerDownRight {...ICON_SM} />
      <p className={styles.recordText}>
        {named(t(`subSession.record.${said}`, { title: SLOT }), title)}
        {other && (
          <>
            {' '}
            <span className={styles.recordWith}>
              <WithAgent agent={other} />
            </span>
          </>
        )}
        {why && <span> · {why}</span>}
        {held && <span> · {t(`subSession.record.${held}How`)}</span>}
      </p>
      {state === 'starting' && (
        <span className={styles.recordEnd} aria-hidden="true">
          <DotsSpinner isSmall />
        </span>
      )}
      {state === 'started' && ask?.session && (
        <StartedEnd tabId={tabId} session={ask.session} title={title} />
      )}
      {state === 'refused' && ask?.refusal === 'signedOut' && (
        <SignInWay tabId={tabId} agent={ask.provider ?? own} />
      )}
    </div>
  );
}
