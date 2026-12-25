import { MessageCircle, RotateCcw, SquareTerminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { showChatPane } from './chatActions';
import { isWaitedFor } from './chatModel';
import { useChatStore } from './chatStore';
import styles from './TerminalChatBar.module.css';
import { answerInTerminal } from './viewer/daemonCommands';
import { useEngineFailures } from './viewer/engineFailure';

/** The first card the conversation waits on that the CLI's own dialog could take instead. */
function useWaitingCard(tabId: string): string | null {
  return useChatStore((state) => {
    if (!state.viewers[tabId]) return null;
    const card = state.chats[tabId]?.items.find(
      (item) => isWaitedFor(item) && item.request !== 'session',
    );
    return card?.id ?? null;
  });
}

/**
 * Over the terminal pane of a chat tab: Claude waits on a card in the chat, which stays there
 * until answered (`stage2.md`, 檢視者與卡片); or the daemon could not keep running the
 * conversation, which can start again, taking it up where it was.
 */
export function TerminalChatBar({ tabId, onReopen }: { tabId: string; onReopen: () => void }) {
  const { t } = useTranslation();
  const isOnDaemon = useChatStore((state) => state.viewers[tabId] !== undefined);
  const pane = useChatStore((state) => state.chats[tabId]?.pane);
  const hasFailed = useEngineFailures((state) => state.tabs[tabId] === true);
  const card = useWaitingCard(tabId);
  if (!isOnDaemon) return null;
  if (hasFailed) {
    return (
      <div className={styles.bar}>
        <Banner
          tone="warn"
          className={styles.banner}
          actions={
            <Button size="small" icon={<RotateCcw />} onPress={onReopen}>
              {t('chat.engine.reopen')}
            </Button>
          }
        >
          <span className={styles.text}>{t('chat.engine.failed')}</span>
        </Banner>
      </div>
    );
  }
  if (pane !== 'terminal' || card === null) return null;
  return (
    <div className={styles.bar}>
      <Banner
        tone="info"
        className={styles.banner}
        actions={
          <>
            <Button
              size="small"
              variant="primary"
              icon={<MessageCircle />}
              onPress={() => showChatPane(tabId, 'chat')}
            >
              {t('chat.engine.backToChat')}
            </Button>
            <Button
              size="small"
              icon={<SquareTerminal />}
              onPress={() => answerInTerminal(tabId, card)}
            >
              {t('chat.engine.answerInTerminal')}
            </Button>
          </>
        }
      >
        <span className={styles.text}>{t('chat.engine.waitingInChat')}</span>
      </Banner>
    </div>
  );
}
