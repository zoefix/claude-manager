import type { TFunction } from 'i18next';
import { ArchiveRestore, MonitorDown, Play } from 'lucide-react';
import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { type TabEnd, type TabEndProps, tabEndOf } from '@/features/terminal/tabEnd';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { useFormat } from '@/lib/useFormat';
import { Spinner } from '@/ui/Spinner';
import { useChatStore } from '../chatStore';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { sendButtonOf } from '../queue/sendButton';
import { useAgentName } from '../tabProvider';
import type { PastBlock } from '../viewer/pastBlock';
import { hasConversation } from './endedChat';
import styles from './StoppedBar.module.css';
import { usePastBlock } from './usePastBlock';

/** The way on, as the bar's own button offers it. */
const WAYS_ON = {
  continue: { words: 'terminal.held.continue', Icon: Play },
  takeBack: { words: 'terminal.held.takeBack', Icon: MonitorDown },
  bringBack: { words: 'chat.stopped.bringBack', Icon: ArchiveRestore },
} as const;

interface Facts {
  end: TabEnd;
  /** What its agent did with it, whose name is `name`. */
  block: PastBlock | null;
  name: string;
  /** It never ran here. */
  isPast: boolean;
}

interface Said {
  title: string;
  /** Why it stopped, where the title does not say it. */
  why: string | null;
  /** Null where there is none. */
  on: keyof typeof WAYS_ON | null;
}

function barId(tabId: string): string {
  return `stopped-bar-${tabId}`;
}

/**
 * The bar itself rather than its button: a stray Enter should not start Claude. False when the
 * tab shows none.
 */
export function focusStoppedBar(tabId: string): boolean {
  const bar = document.getElementById(barId(tabId));
  bar?.focus({ preventScroll: true });
  return bar !== null;
}

/** What its agent did with the conversation comes before how it ended here, if it ran at all. */
function saidOf(t: TFunction, { end, block, name, isPast }: Facts): Said {
  if (end.isTakenOver) return { title: end.message, why: null, on: 'takeBack' };
  switch (block) {
    case 'missing':
      return { title: t('chat.stopped.missing', { name }), why: null, on: null };
    case 'archived':
      return { title: t('chat.stopped.archived'), why: null, on: 'bringBack' };
    default:
      if (isPast) return { title: t('chat.stopped.past'), why: null, on: 'continue' };
      if (end.isPlain) return { title: end.message, why: null, on: 'continue' };
      return { title: t('chat.stopped.title'), why: end.message, on: 'continue' };
  }
}

/**
 * Stands where the message box was once the tab's conversation is over: why it ended, what waits
 * to be sent, and the way on. Until its session has gone there is nothing to go on from yet. The
 * same for one that never ran here, and is only shown.
 */
export function StoppedBar({
  tab,
  chatEnded = null,
  recovery = null,
  failure = null,
  isChecking = false,
  onReopen,
  onClose,
}: TabEndProps & { tab: TerminalTab }) {
  const { t } = useTranslation();
  const format = useFormat();
  const end = tabEndOf(t, { tab, chatEnded, recovery, failure });
  const block = usePastBlock(tab.id);
  const name = useAgentName(tab.id);
  const { title, why, on } = saidOf(t, { end, block, name, isPast: tab.isPast === true });
  // What is read of it stops where the copy on this computer does.
  const keptUntil = useChatStore((state) => state.viewers[tab.id]?.viewer.kept?.until);
  const isHeld = useChatStore((state) => hasConversation(state.chats[tab.id]));
  // In another window the conversation goes on, and what waits there with it.
  const waiting = useChatStore((state) =>
    end.isTakenOver || on === null ? 0 : (state.chats[tab.id]?.waiting.length ?? 0),
  );
  // What was not sent, or a used-up limit keeps, is not sent by going on.
  const button = useChatStore((state) => sendButtonOf(state.chats[tab.id]));

  // biome-ignore lint/correctness/useExhaustiveDependencies: only on the way in.
  useEffect(() => {
    // The box had the keyboard and is gone: it would be left with nothing.
    const active = document.activeElement;
    if (active === document.body || active?.closest('[inert]')) focusStoppedBar(tab.id);
  }, []);

  const way = on && WAYS_ON[on];
  return (
    <section id={barId(tab.id)} className={styles.bar} aria-label={title} tabIndex={-1}>
      <div className={styles.info} role="status">
        <span className={styles.title}>{title}</span>
        {why && <span className={styles.line}>{why}</span>}
        {on === null && isHeld && <span className={styles.line}>{t('chat.stopped.readOnly')}</span>}
        {keptUntil && isHeld && (
          <span className={styles.line}>
            {t('chat.stopped.kept', { time: format.clock(keptUntil) })}
          </span>
        )}
        {waiting > 0 && (
          <span className={styles.line}>
            {button
              ? t('terminal.held.kept', { count: waiting, button: t(`chat.queue.${button}`) })
              : t('terminal.held.queued', { count: waiting })}
          </span>
        )}
      </div>
      <div className={styles.actions}>
        <ChatButton variant="ghost" onPress={onClose}>
          {t('terminal.closeTab')}
        </ChatButton>
        {way && (
          <ChatButton
            variant="primary"
            isDisabled={tab.phase !== 'exited'}
            isPending={isChecking}
            onPress={onReopen}
          >
            {isChecking ? <Spinner size="small" /> : <way.Icon {...ICON_SM} />}
            {t(way.words)}
          </ChatButton>
        )}
      </div>
    </section>
  );
}
