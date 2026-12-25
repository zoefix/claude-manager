import { CornerDownRight, Folder, GitBranch } from 'lucide-react';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { tildePath } from '@/lib/paths';
import { announce } from '@/ui/LiveRegion';
import { useChatStore } from '../chatStore';
import { hostPath } from '../fileLinks';
import { ChatButton } from '../kit/ChatButton';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { CardPosition, PrimaryKeys, type RequestCardProps } from '../PermissionCard';
import card from '../PermissionCard.module.css';
import { providerName } from '../provider';
import { useTabProvider } from '../tabProvider';
import { usePrimaryShortcut } from '../usePrimaryShortcut';
import styles from './SessionCard.module.css';
import { skipAsked, startAsked } from './subSessionActions';
import { otherAgent, startAskOf } from './subSessionModel';
import { WithAgent } from './WithAgent';

/**
 * The conversation's agent wants to split work off into a conversation of its own, and the person
 * did not ask for it: what it would start, with whom, where, and with which task, for them to
 * start or skip. Once Start is pressed the card stays, starting, until the background service says
 * it started or why not.
 */
export function SessionCard({ tabId, item, position, total }: RequestCardProps) {
  const { t } = useTranslation();
  const own = useTabProvider(tabId);
  const startButton = useRef<HTMLButtonElement>(null);
  const parentCwd = useTerminalStore((state) => state.tabs[tabId]?.cwd ?? '');
  // Where the conversation works now: the card names the folder Start would open in.
  const sessionCwd = useChatStore((state) => state.chats[tabId]?.sessionCwd ?? null);
  const request = startAskOf(item.input);
  const isFirst = position === 1;
  const isStarting = item.isAnswering === true;
  const start = () => {
    startAsked(tabId, item.id);
    // The button says so itself when it has the focus; ⌘↩ from the box leaves it elsewhere.
    if (document.activeElement !== startButton.current) announce(t('subSession.card.starting'));
  };
  usePrimaryShortcut(startButton, isFirst && !isStarting, start);
  if (!request) return null;
  const guest = request.folder ?? sessionCwd;
  const folder = tildePath(guest ? hostPath(guest, parentCwd) : parentCwd);
  const other = otherAgent(request.provider, own);

  return (
    <section className={card.card} aria-label={t('subSession.card.title')}>
      <div className={card.title}>
        <span className={card.dot} aria-hidden="true" />
        <h3 className={card.heading}>{t('subSession.card.title')}</h3>
        <CardPosition position={position} total={total} />
      </div>
      <p className={card.description}>{t('subSession.card.lead', { agent: providerName(own) })}</p>
      <div className={styles.session}>
        <div className={styles.head}>
          <CornerDownRight {...ICON_SM} className={styles.elbow} />
          <span className={styles.name}>{request.title}</span>
        </div>
        <div className={styles.meta}>
          {other && <WithAgent agent={other} />}
          <span className={styles.place} title={folder}>
            <Folder {...ICON_XS} />
            <span className="visually-hidden">{t('subSession.card.folder')} </span>
            <span className={styles.path}>{folder}</span>
          </span>
          {request.worktree && (
            <span className={styles.chip}>
              <GitBranch {...ICON_XS} />
              {t('subSession.card.worktree')}
            </span>
          )}
        </div>
        {/* biome-ignore lint/a11y/useSemanticElements: a fieldset holds form controls; this is text. */}
        <div
          className={styles.task}
          role="group"
          aria-label={t('subSession.card.task')}
          // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
          tabIndex={0}
        >
          <p className={styles.taskText}>{request.prompt.trim()}</p>
        </div>
      </div>
      <div className={`${card.actions} ${styles.actions}`}>
        <div className={card.refuse}>
          <ChatButton isDisabled={isStarting} onPress={() => skipAsked(tabId, item.id)}>
            {t('subSession.card.skip')}
          </ChatButton>
        </div>
        <div className={card.accept}>
          <ChatButton ref={startButton} variant="primary" isPending={isStarting} onPress={start}>
            {isStarting ? (
              <>
                <DotsSpinner isSmall />
                {t('subSession.card.starting')}
              </>
            ) : (
              <>
                {t('subSession.card.start')}
                {isFirst && <PrimaryKeys />}
              </>
            )}
          </ChatButton>
        </div>
      </div>
    </section>
  );
}
