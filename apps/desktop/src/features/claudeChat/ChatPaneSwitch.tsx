import { MessageCircle, SquareTerminal } from 'lucide-react';
import './chatTheme.css';
import { useRef } from 'react';
import { Radio, RadioGroup, SelectionIndicator } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useShownChat } from '@/features/terminal/shownChat';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './ChatPaneSwitch.module.css';
import { showChatPane } from './chatActions';
import type { ChatPane } from './chatModel';
import { useChatStore } from './chatStore';
import { PANE_SWITCH_KEYS, usePaneSwitchKeys } from './paneSwitchKeys';
import { useHasTabTerminal } from './tabProvider';

/**
 * 對話｜終端機: two views of the same running conversation, the chosen one on a raised thumb that
 * glides over from the other. Ctrl+` flips them while the switch is at hand.
 */
export function PaneSwitch({
  value,
  onChange,
  className,
  labelClassName,
}: {
  value: ChatPane;
  onChange: (pane: ChatPane) => void;
  className?: string;
  /** On each view's name, for a place that lets the names go when it is narrow. */
  labelClassName?: string;
}) {
  const { t } = useTranslation();
  const group = useRef<HTMLDivElement>(null);
  usePaneSwitchKeys(group, () => onChange(value === 'chat' ? 'terminal' : 'chat'));

  const label = classNames(styles.label, labelClassName);
  return (
    <RadioGroup
      ref={group}
      className={classNames(styles.switch, className)}
      aria-label={t('chat.paneLabel')}
      orientation="horizontal"
      value={value}
      onChange={(next) => onChange(next as ChatPane)}
    >
      <Tooltip content={t('chat.paneChat')} shortcut={PANE_SWITCH_KEYS}>
        <Radio value="chat" aria-label={t('chat.paneChat')} className={styles.segment}>
          <SelectionIndicator className={styles.thumb} isSelected={value === 'chat'} />
          <MessageCircle aria-hidden="true" />
          <span className={label}>{t('chat.paneChat')}</span>
        </Radio>
      </Tooltip>
      <Tooltip content={t('chat.paneTerminal')} shortcut={PANE_SWITCH_KEYS}>
        <Radio value="terminal" aria-label={t('chat.paneTerminal')} className={styles.segment}>
          <SelectionIndicator className={styles.thumb} isSelected={value === 'terminal'} />
          <SquareTerminal aria-hidden="true" />
          <span className={label}>{t('chat.paneTerminal')}</span>
        </Radio>
      </Tooltip>
    </RadioGroup>
  );
}

/** Chat or terminal for one tab, once its chat is up, and as long as it is there to read. */
export function ChatPaneSwitch({ tabId }: { tabId: string }) {
  const phase = useChatStore((state) => state.chats[tabId]?.phase);
  const pane = useChatStore((state) => state.chats[tabId]?.pane);
  const { isOver, isShown } = useShownChat(useTerminalStore((state) => state.tabs[tabId] ?? null));
  const hasTerminal = useHasTabTerminal(tabId);
  if (!hasTerminal || pane === undefined || !(phase === 'active' || isOver || isShown)) return null;
  return <PaneSwitch value={pane} onChange={(next) => showChatPane(tabId, next)} />;
}
