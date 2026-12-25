import { ArrowUp, Square } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { shortcutLabel } from '@/lib/platform';
import { stopTurn } from './chatActions';
import { ChatTooltip } from './kit/ChatTooltip';
import { TELL_NOW_KEYS } from './queue/TellNowButton';
import styles from './SendControls.module.css';

const SEND_NOW_KEYS = '⌘↩';

/**
 * The one button at the end of the message box. While Claude works and nothing is typed it stops
 * the turn; anything typed makes it Send again, which then waits its turn (or goes at once, with
 * `atOnce`). It stays the same button throughout, so focus stays on it while it changes. Right
 * after a send it stays Send (`isHolding`), so the second click of a double click never stops the
 * turn.
 */
export function SendControls({
  tabId,
  isWorking,
  hasDraft,
  isHolding = false,
  waiting,
  isFull,
  canSend,
  canTell = false,
  atOnce,
  onSend,
}: {
  tabId: string;
  isWorking: boolean;
  /** Anything is in the box, text or images, even what cannot be sent yet. */
  hasDraft: boolean;
  /** A send just went out: Stop waits a moment, out of reach of a second click. */
  isHolding?: boolean;
  /** Messages that go on once Stop ended the turn. */
  waiting: number;
  isFull: boolean;
  canSend: boolean;
  /** The turn takes what is typed as well, which its own button does (`TellNowButton`). */
  canTell?: boolean;
  /** A conversation whose messages never wait their turn, and what Stop does with unread ones. */
  atOnce?: { stopHint: string };
  onSend: () => void;
}) {
  const { t } = useTranslation();
  const isStop = isWorking && !hasDraft && !isHolding;
  const isQueued = isWorking && !atOnce;
  const name = isStop ? t('chat.stop') : isQueued ? t('chat.queueSend') : t('chat.send');
  let description: string | undefined;
  if (isStop) description = waiting > 0 ? (atOnce?.stopHint ?? t('chat.stopHint')) : undefined;
  else if (isFull) description = t('chat.queue.full');
  else if (isQueued && canTell)
    description = t('codex.chat.queue.sendHint', {
      tell: shortcutLabel(TELL_NOW_KEYS),
      now: shortcutLabel(SEND_NOW_KEYS),
    });
  else if (isQueued) description = t('chat.queueSendHint', { keys: shortcutLabel(SEND_NOW_KEYS) });
  else description = t('chat.sendHint');
  return (
    <ChatTooltip content={name} description={description} keys={isStop ? 'esc' : undefined}>
      <Button
        className={styles.send}
        data-kind={isStop ? 'stop' : 'send'}
        aria-label={name}
        isDisabled={!isStop && !canSend}
        onPress={isStop ? () => stopTurn(tabId) : onSend}
      >
        <ArrowUp className={styles.arrow} size={16} strokeWidth={2.4} aria-hidden="true" />
        <Square
          className={styles.square}
          size={11}
          fill="currentColor"
          strokeWidth={0}
          aria-hidden="true"
        />
      </Button>
    </ChatTooltip>
  );
}
