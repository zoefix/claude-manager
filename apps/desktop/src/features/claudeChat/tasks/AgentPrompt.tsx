import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { ScrollBox } from '../tools/ScrollBox';
import styles from './AgentPrompt.module.css';

/** What a subagent was told to do, as it was written; a long one scrolls. */
export function AgentPrompt({ text }: { text: string }) {
  const { t } = useTranslation();
  const label = useId();
  return (
    <div className={styles.prompt}>
      <div id={label} className={styles.label}>
        {t('codex.chat.subagent.prompt')}
      </div>
      <div className={styles.frame}>
        <ScrollBox labelledBy={label} content={text} look="bare">
          <p className={styles.words}>{text}</p>
        </ScrollBox>
      </div>
    </div>
  );
}
