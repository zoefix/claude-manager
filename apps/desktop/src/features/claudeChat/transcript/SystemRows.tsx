import { ChevronDown, ChevronRight, CircleAlert, Info, SquareTerminal, Unplug } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import styles from '../ChatTranscript.module.css';
import type { ChatItem, ChatMode } from '../chatModel';
import { useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { PLAN_FOLLOW_MODES } from '../plan/planFollowUp';
import { hasTerminal, providerName } from '../provider';
import { useTabProvider } from '../tabProvider';
import { openTasksPanel } from '../tasks/tasksActions';
import { useCloseMenu, useMenuOffer } from '../useCloseMenu';
import { NOT_KEPT } from '../viewer/attachmentsNotKept';
import { notSentKey } from '../viewer/notSent';
import { codexNoticeWords } from './codexNotices';
import { ResumedMark } from './ResumedMark';
import { TurnErrorRow } from './TurnErrorRow';
import { turnErrorKind } from './turnErrors';
import { unsentImageWords } from './unsentImageWords';

const MODE_NAMES: readonly ChatMode[] = [
  'default',
  'acceptEdits',
  'plan',
  'auto',
  'bypass',
  'dontAsk',
];

const FOLDED_LINES = 3;

/** A quiet line of the view's own: a notice, or what a slash command said. */
export function SystemRow({
  itemId,
  children,
  isError,
  icon,
}: {
  itemId?: string;
  children: ReactNode;
  isError?: boolean;
  /** In place of the notice's own; a small icon (`ICON_SM`). */
  icon?: ReactNode;
}) {
  return (
    <div className={styles.system} data-item-id={itemId} data-error={isError || undefined}>
      {icon ?? (isError ? <CircleAlert {...ICON_SM} /> : <Info {...ICON_SM} />)}
      <div className={styles.systemText}>{children}</div>
    </div>
  );
}

/**
 * A card nobody answered in time: Claude Code asks it in the computer's terminal now, where only
 * the person answers it.
 */
export function ExpiredRow({ onShowTerminal }: { onShowTerminal?: (() => void) | undefined }) {
  const { t } = useTranslation();
  return (
    <SystemRow icon={<SquareTerminal {...ICON_SM} />}>
      <span>{t('chat.permissionExpired')}</span>
      {onShowTerminal && (
        <button type="button" className={styles.link} onClick={onShowTerminal}>
          {t('chat.showTerminal')}
        </button>
      )}
    </SystemRow>
  );
}

type NoticeItem = Extract<ChatItem, { kind: 'notice' }>;

/** The turn stopped; what it had started in the background did not. */
function StoppedRow({ tabId, item }: { tabId: string | undefined; item: NoticeItem }) {
  const { t } = useTranslation();
  const count = Number(item.detail);
  if (!(count > 0)) return <SystemRow itemId={item.id}>{t('chat.turnStopped')}</SystemRow>;
  return (
    <SystemRow itemId={item.id}>
      <span>{t('chat.turnStoppedTasks', { count })}</span>
      {tabId && (
        <button type="button" className={styles.link} onClick={() => openTasksPanel(tabId)}>
          {t('chat.tasks.lineOpen')}
        </button>
      )}
    </SystemRow>
  );
}

export function NoticeRow({
  tabId,
  item,
  onShowTerminal,
}: {
  /** The conversation it is in: a menu that holds its terminal can be closed from the row. */
  tabId?: string;
  item: NoticeItem;
  /** Left out where the conversation has no terminal. */
  onShowTerminal?: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const provider = useTabProvider(tabId);
  const name = providerName(provider);
  const menu = useMenuOffer(tabId, item);
  const plain = (text: string) => <SystemRow itemId={item.id}>{text}</SystemRow>;
  if (item.code === 'turn_stopped') return <StoppedRow tabId={tabId} item={item} />;
  if (item.code === 'turn_stopped_for_person') return plain(t('chat.turnStoppedForYou'));
  if (item.code === 'history_partial') return plain(t('chat.history.resumePartial'));
  if (item.code === 'history_failed') return plain(t('chat.history.resumeFailed', { name }));
  if (item.code === 'events_lost') {
    return plain(t(hasTerminal(provider) ? 'chat.eventsLost' : 'codex.chat.eventsLost'));
  }
  if (item.code === 'replay_truncated') return plain(t('chat.host.truncated'));
  if (item.code === 'host_ended') return <ResumedMark item={item} />;
  const codexWords = codexNoticeWords(item, t);
  if (codexWords !== null) {
    const icon = item.code === 'codex_retrying' ? <Unplug {...ICON_SM} /> : undefined;
    return (
      <SystemRow itemId={item.id} icon={icon}>
        <span className={styles.commandText}>{codexWords}</span>
      </SystemRow>
    );
  }
  if (item.code === 'model_reread') return plain(t('chat.model.reread', { name: item.detail }));
  if (item.code === 'effort_reread') return plain(t('chat.effort.reread', { name: item.detail }));
  if (item.code === 'file_failed' && item.detail === NOT_KEPT) {
    return (
      <SystemRow itemId={item.id} isError>
        {t('chat.file.notKept')}
      </SystemRow>
    );
  }
  if (item.code === 'full_access_ended') {
    const mode = MODE_NAMES.find((entry) => entry === item.detail) ?? 'default';
    return plain(t('chat.mode.fullAccessEnded', { mode: t(`chat.mode.${mode}`) }));
  }
  if (item.code === 'mode_switch_failed') {
    const mode = MODE_NAMES.find((entry) => entry === item.detail);
    return (
      <SystemRow itemId={item.id} isError>
        {t('chat.mode.switchFailed', { mode: mode ? t(`chat.mode.${mode}`) : item.detail })}
      </SystemRow>
    );
  }
  if (item.code === 'engine_switch_failed') {
    return (
      <SystemRow itemId={item.id} isError>
        {t('engine.picker.switchFailed')}
      </SystemRow>
    );
  }
  if (item.code === 'turn_interrupted') {
    return (
      <SystemRow itemId={item.id} isError>
        {t('chat.turnInterrupted', { name })}
      </SystemRow>
    );
  }
  if (item.code === 'plan_mode_failed') {
    const mode = PLAN_FOLLOW_MODES.find((entry) => entry === item.detail);
    return (
      <SystemRow itemId={item.id} isError>
        {t('chat.planApproval.modeFailed', { mode: mode ? t(`chat.mode.${mode}`) : item.detail })}
      </SystemRow>
    );
  }
  const failure = item.code === 'turn_error' ? turnErrorKind(item, provider) : null;
  if (failure) {
    return (
      <TurnErrorRow tabId={tabId} item={item} kind={failure} onShowTerminal={onShowTerminal} />
    );
  }
  const title =
    item.code === 'turn_error'
      ? t('chat.turnError')
      : item.code === 'image_failed'
        ? t('chat.image.failed')
        : item.code === 'file_failed'
          ? t('chat.file.failed')
          : item.code === 'disk_full'
            ? t('chat.file.diskFull')
            : item.code === 'message_too_long'
              ? t('chat.file.tooLong')
              : t('chat.submitFailed');
  const notSent = item.code === 'submit_failed' ? notSentKey(item.detail) : null;
  const isNotStarted = item.code === 'turn_not_started';
  // Why the terminal's box turned the message away, and what to do there; the words stay in
  // the composer for sending again.
  const text =
    item.code === 'submit_blocked'
      ? t(blockedWords(item.detail, menu))
      : item.code === 'answer_expired'
        ? t('chat.answerExpired')
        : isNotStarted
          ? t('chat.turnNotStarted')
          : notSent
            ? t(notSent)
            : item.detail
              ? t('chat.failedWith', { what: title, why: item.detail })
              : (unsentImageWords(item, name, t) ?? title);
  return (
    <div className={styles.error} role="alert" data-item-id={item.id}>
      <CircleAlert {...ICON_SM} />
      <span className={styles.errorText}>
        {text}
        {isNotStarted && item.detail && <q className={styles.errorQuote}>{item.detail}</q>}
      </span>
      {menu && tabId && <CloseMenuButton tabId={tabId} />}
      {onShowTerminal && (
        <button type="button" className={styles.errorAction} onClick={onShowTerminal}>
          {t('chat.showTerminal')}
        </button>
      )}
    </div>
  );
}

function blockedWords(detail: string, isMenu: boolean) {
  if (detail !== 'dialog') return 'chat.submitBlocked.draft';
  return isMenu ? 'chat.submitBlocked.menu' : 'chat.submitBlocked.dialog';
}

function CloseMenuButton({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const { close, isPending } = useCloseMenu(tabId);
  return (
    <button
      type="button"
      className={styles.errorAction}
      data-primary
      disabled={isPending}
      onClick={() => void close()}
    >
      {t('chat.menu.close')}
    </button>
  );
}

/** A slash command's output, or a word about where it went when it draws in the terminal. */
export function CommandRow({
  item,
  onShowTerminal,
}: {
  item: Extract<ChatItem, { kind: 'command' }>;
  onShowTerminal?: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  useOpenOnFind(() => setIsOpen(true), item.id);
  const { name, text } = item;
  if (!text) {
    return (
      <SystemRow itemId={item.id}>
        {t('chat.commandInTerminal', { name })}{' '}
        {onShowTerminal && (
          <button type="button" className={styles.link} onClick={onShowTerminal}>
            {t('chat.showTerminal')}
          </button>
        )}
      </SystemRow>
    );
  }
  const lines = text.split('\n');
  const isLong = lines.length > FOLDED_LINES;
  return (
    <SystemRow itemId={item.id}>
      <span className={styles.commandText}>
        {isLong && !isOpen ? lines.slice(0, FOLDED_LINES).join('\n') : text}
      </span>
      {isLong && (
        <button
          type="button"
          className={styles.link}
          aria-expanded={isOpen}
          onClick={() => setIsOpen((open) => !open)}
        >
          {isOpen ? t('chat.showLess') : t('chat.showMore')}
          {isOpen ? <ChevronDown {...ICON_SM} /> : <ChevronRight {...ICON_SM} />}
        </button>
      )}
    </SystemRow>
  );
}
