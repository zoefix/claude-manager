import { useNavigate } from '@tanstack/react-router';
import { type KeyboardEvent, useEffect, useId, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import { useNow } from '@/lib/useFormat';
import { RecentSessions, ViewAllSessions } from '../history/RecentSessions';
import { ChatButton } from '../kit/ChatButton';
import { isShown } from '../kit/isShown';
import { canDo, namedInList } from '../provider';
import { useTabProvider } from '../tabProvider';
import { useWorktreePlaces } from './useWorktreePlaces';
import styles from './WorktreeList.module.css';
import { WorktreeListRow } from './WorktreeListRow';
import { refreshWorktrees, setEmptySegment } from './worktreeActions';
import type { WorktreeRow } from './worktreeModel';
import { type EmptySegment, useTabWorktrees, useWorktreeUsers } from './worktreeStore';

const SEGMENTS: readonly EmptySegment[] = ['recent', 'worktrees'];
const STAGGERED_ROWS = 12;

/** Newest activity first; a worktree nobody has used yet goes last, then by name. */
function byActivity(a: WorktreeRow, b: WorktreeRow): number {
  if (a.lastActiveAt !== b.lastActiveAt) {
    if (a.lastActiveAt === null) return 1;
    if (b.lastActiveAt === null) return -1;
    return b.lastActiveAt - a.lastActiveAt;
  }
  return a.name.localeCompare(b.name);
}

/** Two quiet tabs: Left and Right move between them, and the one moved to is shown. */
function ListTabs({
  tabId,
  segment,
  count,
  baseId,
}: {
  tabId: string;
  segment: EmptySegment;
  count: number;
  baseId: string;
}) {
  const { t } = useTranslation();
  const tabs = useRef<Partial<Record<EmptySegment, HTMLButtonElement | null>>>({});

  const select = (next: EmptySegment) => {
    setEmptySegment(tabId, next);
    tabs.current[next]?.focus();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const last = SEGMENTS.length - 1;
    const at = SEGMENTS.indexOf(segment);
    const to =
      event.key === 'ArrowRight'
        ? (at + 1) % SEGMENTS.length
        : event.key === 'ArrowLeft'
          ? (at + last) % SEGMENTS.length
          : event.key === 'Home'
            ? 0
            : event.key === 'End'
              ? last
              : -1;
    const next = SEGMENTS[to];
    if (!next) return;
    event.preventDefault();
    select(next);
  };

  return (
    <div className={styles.tabs} role="tablist" onKeyDown={onKeyDown}>
      {SEGMENTS.map((id) => (
        <button
          key={id}
          ref={(element) => {
            tabs.current[id] = element;
          }}
          type="button"
          role="tab"
          id={`${baseId}-${id}`}
          className={styles.tab}
          aria-selected={segment === id}
          aria-controls={`${baseId}-panel`}
          tabIndex={segment === id ? 0 : -1}
          onClick={() => select(id)}
        >
          {id === 'recent' ? t('chat.history.recent') : t('chat.worktree.list.tab')}
          {id === 'worktrees' && count > 0 && (
            // The space is for whoever hears the name; the gap already sets them apart for the eye.
            <>
              {' '}
              <span className={styles.count}>{count}</span>
            </>
          )}
        </button>
      ))}
    </div>
  );
}

function Skeleton() {
  return (
    <div className={styles.skeleton} aria-hidden="true">
      {[58, 72, 46].map((width) => (
        <span key={width} style={{ width: `${width}%` }} />
      ))}
    </div>
  );
}

/**
 * The managed worktrees of the folder's repository, newest activity first. Their state is read
 * when the list shows and again whenever the person comes back to the window.
 */
export function WorktreeList({ tabId, isNarrow = false }: { tabId: string; isNarrow?: boolean }) {
  const { t } = useTranslation();
  const now = useNow();
  const navigate = useNavigate();
  const { rows, listState, isListPartial, hasDetail, removing } = useTabWorktrees(tabId);
  const users = useWorktreeUsers();
  const places = useWorktreePlaces(tabId);
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const account = useInstanceBySlot(slot ?? -1)?.instance;
  const root = useRef<HTMLDivElement>(null);
  const sorted = useMemo(() => [...rows].sort(byActivity), [rows]);

  useEffect(() => {
    refreshWorktrees(tabId, true);
    const onFocus = () => {
      if (isShown(root.current)) refreshWorktrees(tabId, true);
    };
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [tabId]);

  const goToTab = (id: string) => {
    const terminal = useTerminalStore.getState();
    const target = terminal.tabs[id];
    if (!target) return;
    terminal.activateTab(target.slot, id);
    // Another account's tab is in that account's workspace.
    if (target.slot !== terminal.tabs[tabId]?.slot) {
      void navigate({ to: '/accounts/$slot', params: { slot: target.slot } });
    }
  };

  /** What had the keyboard is going away: the tab that names this list takes it. */
  const focusTab = () => {
    const tab = root.current?.closest('[role="tabpanel"]')?.getAttribute('aria-labelledby');
    (tab ? document.getElementById(tab) : null)?.focus({ preventScroll: true });
  };

  return (
    <div ref={root} className={styles.list} data-narrow={isNarrow || undefined}>
      {listState === 'failed' ? (
        <div className={styles.message}>
          <p>{t('chat.worktree.list.failed')}</p>
          <ChatButton
            size="small"
            onPress={() => {
              refreshWorktrees(tabId, true);
              focusTab();
            }}
          >
            {t('chat.history.retry')}
          </ChatButton>
        </div>
      ) : sorted.length === 0 ? (
        listState === 'ready' ? (
          <p className={styles.message}>{t('chat.worktree.list.empty')}</p>
        ) : (
          <Skeleton />
        )
      ) : (
        <>
          <ul className={styles.rows}>
            {sorted.map((row, index) => (
              <WorktreeListRow
                key={row.path}
                tabId={tabId}
                row={row}
                agent={row.session === null ? null : namedInList(account ?? {}, row.provider)}
                userTab={users.get(row.path) ?? null}
                hasDetail={hasDetail}
                isRemoving={removing.includes(row.path)}
                isNarrow={isNarrow}
                now={now}
                order={Math.min(index, STAGGERED_ROWS)}
                places={places}
                onGoToTab={goToTab}
                onRemoved={focusTab}
              />
            ))}
          </ul>
          {isListPartial && (
            <p className={styles.partial}>
              {t('chat.worktree.list.partial', { count: sorted.length })}
            </p>
          )}
        </>
      )}
    </div>
  );
}

/**
 * What a new tab lists under its greeting: the folder's recent conversations and, once its
 * repository has worktrees (or the person asked for them), those beside them on a second tab. An
 * agent that works in none yet has the conversations alone.
 */
export function ChatLists({ tabId, isNarrow = false }: { tabId: string; isNarrow?: boolean }) {
  const { repo, rows, segment } = useTabWorktrees(tabId);
  const canUseThem = canDo(useTabProvider(tabId), 'worktree');
  const baseId = useId();
  const isAsked = rows.length > 0 || segment === 'worktrees';
  const hasTabs = canUseThem && repo?.state === 'ready' && isAsked;
  const showsWorktrees = hasTabs && segment === 'worktrees';
  const panel = hasTabs
    ? { role: 'tabpanel', id: `${baseId}-panel`, 'aria-labelledby': `${baseId}-${segment}` }
    : {};
  return (
    <div className={styles.lists}>
      {hasTabs && (
        <div className={styles.head}>
          <ListTabs tabId={tabId} segment={segment} count={rows.length} baseId={baseId} />
          {!showsWorktrees && <ViewAllSessions tabId={tabId} />}
        </div>
      )}
      {/* The same element with or without tabs: the list under it never starts over. */}
      <div {...panel} className={styles.panel}>
        {showsWorktrees ? (
          <WorktreeList tabId={tabId} isNarrow={isNarrow} />
        ) : (
          <RecentSessions tabId={tabId} isUnderTabs={hasTabs} />
        )}
      </div>
    </div>
  );
}
