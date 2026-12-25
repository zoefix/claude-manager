import { ChevronRight } from 'lucide-react';
import { useId, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { projectKey } from '@/features/sidebar/projectPaths';
import { revealProject, setShowHeadless, useShowHeadless } from '@/features/sidebar/sidebarStore';
import { useConversationLabel } from '@/features/terminal/conversationLabel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import { useNow } from '@/lib/useFormat';
import { ChatButton } from '../kit/ChatButton';
import { ICON_XS } from '../kit/icons';
import { previewSession, refreshSessions } from './historyActions';
import type { SessionSummary } from './historyProtocol';
import { NO_SESSIONS, useHistoryStore } from './historyStore';
import { OriginLabel } from './OriginLabel';
import styles from './RecentSessions.module.css';
import { SessionTime } from './SessionTime';
import { useOrigins } from './useOrigins';

const SHOWN = 5;

/**
 * The sessions to list: those that only ever ran headless (`claude -p` — scripts, tasks another
 * account handed out) only when the account's list shows them too.
 */
export function listed(
  sessions: readonly SessionSummary[],
  showHeadless: boolean,
): readonly SessionSummary[] {
  return showHeadless ? sessions : sessions.filter((session) => !session.isHeadless);
}

/**
 * Shows every conversation of this folder in the conversation list, once there are more than the
 * first page shows.
 */
export function ViewAllSessions({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const tab = useTerminalStore((state) => state.tabs[tabId]);
  const instance = useInstanceBySlot(tab?.slot ?? -1)?.instance.id;
  const showHeadless = useShowHeadless(instance);
  const hasMore = useHistoryStore(
    (state) => listed(state.tabs[tabId]?.sessions ?? NO_SESSIONS, showHeadless).length > SHOWN,
  );
  if (!hasMore || !tab || !instance) return null;
  // The list comes out (beside the conversation, or over a narrow card) and scrolls there.
  const showAll = () => revealProject(instance, projectKey(tab.cwd));
  return (
    <button type="button" className={styles.all} onClick={showAll}>
      {t('chat.history.viewAll')}
      <ChevronRight {...ICON_XS} />
    </button>
  );
}

/**
 * The latest few sessions on a new tab's first page. On its own it says nothing until there are
 * some; under the tabs that name it (`isUnderTabs`) it has no heading, and says so when empty.
 */
export function RecentSessions({
  tabId,
  isUnderTabs = false,
}: {
  tabId: string;
  isUnderTabs?: boolean;
}) {
  const { t } = useTranslation();
  const now = useNow();
  const heading = useId();
  const all = useHistoryStore((state) => state.tabs[tabId]?.sessions ?? NO_SESSIONS);
  const listState = useHistoryStore((state) => state.tabs[tabId]?.listState);
  const tab = useTerminalStore((state) => state.tabs[tabId] ?? null);
  const { place } = useConversationLabel(tab);
  const account = useInstanceBySlot(tab?.slot ?? -1)?.instance.id;
  const showHeadless = useShowHeadless(account);
  const sessions = useMemo(() => listed(all, showHeadless), [all, showHeadless]);
  const origins = useOrigins(tabId, sessions);
  if (sessions.length === 0) {
    if (!isUnderTabs) return null;
    if (listState === 'failed') {
      return (
        <div className={styles.message}>
          <p>{t('chat.history.failed')}</p>
          <ChatButton size="small" onPress={() => refreshSessions(tabId)}>
            {t('chat.history.retry')}
          </ChatButton>
        </div>
      );
    }
    if (all.length > 0 && account) {
      // As the conversation list says it: none is missing, and they are a click away.
      return (
        <div className={styles.message}>
          <p>{t('sidebar.filter.onlyHeadless', { count: all.length })}</p>
          <ChatButton size="small" onPress={() => setShowHeadless(account, true)}>
            {t('sidebar.filter.showHeadless')}
          </ChatButton>
        </div>
      );
    }
    return listState === 'ready' ? (
      <p className={styles.message}>{t('chat.history.empty')}</p>
    ) : null;
  }
  return (
    <section className={styles.recent} aria-labelledby={isUnderTabs ? undefined : heading}>
      {!isUnderTabs && (
        <div className={styles.head}>
          <h4 id={heading} className={styles.heading}>
            {t('chat.history.recent')}
          </h4>
          <ViewAllSessions tabId={tabId} />
        </div>
      )}
      <ul className={styles.list}>
        {sessions.slice(0, SHOWN).map((session, index) => {
          const origin = origins.get(session.id);
          return (
            <li key={session.id} style={{ '--row': index } as React.CSSProperties}>
              <button
                type="button"
                className={styles.row}
                onClick={() => previewSession(tabId, session)}
              >
                <span className={styles.title}>{session.title || place}</span>
                {session.isHeadless && (
                  <span className={styles.headless}>{t('sidebar.row.headless')}</span>
                )}
                {origin && <OriginLabel origin={origin} className={styles.origin} />}
                <SessionTime className={styles.time} updatedAt={session.updatedAt} now={now} />
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
