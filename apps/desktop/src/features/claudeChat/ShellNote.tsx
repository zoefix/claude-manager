import { useTranslation } from 'react-i18next';
import { showChatPane } from './chatActions';
import { useChatStore } from './chatStore';
import { ChatButton } from './kit/ChatButton';
import { hasTerminal, providerName } from './provider';
import { useTabProvider } from './tabProvider';
import styles from './worktree/WorktreeNote.module.css';

/**
 * What Claude Code's own box would run in a shell; from here it goes as words (`typing.rs`). A
 * Chinese or Japanese keyboard types the wide `！`.
 */
const SHELL_COMMAND = /^\s*[!！]\s*[^\s!！]/;

/** Above the message box while it holds a `!` command: that it is not run from here, and where. */
export function ShellNote({ tabId, text }: { tabId: string; text: string }) {
  const { t } = useTranslation();
  const provider = useTabProvider(tabId);
  const isActive = useChatStore((state) => state.chats[tabId]?.phase === 'active');
  if (!SHELL_COMMAND.test(text)) return null;
  const runsThere = hasTerminal(provider);
  const note = runsThere
    ? t('chat.shellNote', { mark: '!' })
    : t('codex.chat.shellNote', { mark: '!', name: providerName(provider) });
  return (
    <div className={styles.note} role="status">
      <p className={styles.text}>{note}</p>
      {isActive && runsThere && (
        <ChatButton size="small" variant="ghost" onPress={() => showChatPane(tabId, 'terminal')}>
          {t('chat.mcp.openTerminal')}
        </ChatButton>
      )}
    </div>
  );
}
