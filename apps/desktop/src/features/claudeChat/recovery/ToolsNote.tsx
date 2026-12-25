import { useTranslation } from 'react-i18next';
import { useChatStore } from '../chatStore';
import styles from './RecoveryNote.module.css';

/**
 * Above the box while the conversation goes on without Claude Manager's tools, which did not get
 * ready before it had to open: what it lacks, and how the person gets them.
 */
export function ToolsNote({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const lacksTools = useChatStore((state) => state.chats[tabId]?.lacksTools === true);
  if (!lacksTools) return null;
  return (
    <p className={styles.note} role="status">
      <span className={styles.what}>{t('chat.noTools.what')}</span>
      <span className={styles.hint}>{t('chat.noTools.hint')}</span>
    </p>
  );
}
