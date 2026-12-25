import { SquareTerminal } from 'lucide-react';
import { showChatPane } from '../chatActions';
import { ChatButton } from '../kit/ChatButton';
import { ICON } from '../kit/icons';
import styles from './StartPromptNote.module.css';
import { useStartPromptWords } from './startPromptWords';

/**
 * Above the box while the conversation has not begun and waits for the person in its terminal:
 * for what, and the way there. The terminal then shows until that is answered, and what they sent
 * meanwhile goes in by itself (`viewer/daemonFollow.ts`).
 */
export function StartPromptNote({ tabId }: { tabId: string }) {
  const words = useStartPromptWords(tabId);
  if (!words) return null;
  return (
    <div className={styles.note}>
      <SquareTerminal {...ICON} className={styles.glyph} />
      <div className={styles.body}>
        <p className={styles.words} role="status">
          <span className={styles.what}>{words.what}</span>
          <span className={styles.hint}>{words.hint}</span>
        </p>
        <ChatButton size="small" variant="primary" onPress={() => showChatPane(tabId, 'terminal')}>
          {words.action}
        </ChatButton>
      </div>
    </div>
  );
}
