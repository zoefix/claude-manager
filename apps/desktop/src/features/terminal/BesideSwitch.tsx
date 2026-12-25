import { MessageCircle, SquareTerminal } from 'lucide-react';
import { useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { PANE_SWITCH_KEYS, usePaneSwitchKeys } from '@/features/claudeChat/paneSwitchKeys';
import { Tooltip } from '@/ui/Tooltip';
import styles from './BesideSwitch.module.css';
import { goBackToChat, goOnInTerminal, useCanGoOnInTerminal } from './besideChat';
import { useShownChat } from './shownChat';
import type { TerminalTab } from './terminalStore';

/**
 * Where a conversation has no terminal of its own (`besideChat.ts`): 「在終端機繼續」 in its chat,
 * once there is something to go on with, and 「回到對話」 in that terminal. They stand where other
 * conversations have 對話｜終端機, and answer the same keys.
 */
export function BesideSwitch({ tab }: { tab: TerminalTab }) {
  const { t } = useTranslation();
  const button = useRef<HTMLButtonElement>(null);
  const isActive = useChatStore((state) => state.chats[tab.id]?.phase === 'active');
  const { isOver, isShown } = useShownChat(tab);
  const canGoOn = useCanGoOnInTerminal(tab) && (isActive || isOver || isShown);
  const go = tab.continues ? goBackToChat : canGoOn ? goOnInTerminal : null;
  usePaneSwitchKeys(button, () => go?.(tab.id));
  if (!go) return null;
  const label = t(tab.continues ? 'chat.backToChat' : 'chat.goOnInTerminal');
  return (
    <Tooltip content={label} shortcut={PANE_SWITCH_KEYS}>
      <Button ref={button} className={styles.button} aria-label={label} onPress={() => go(tab.id)}>
        {tab.continues ? (
          <MessageCircle aria-hidden="true" />
        ) : (
          <SquareTerminal aria-hidden="true" />
        )}
        <span className={styles.label}>{label}</span>
      </Button>
    </Tooltip>
  );
}
