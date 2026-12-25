import { FastForward } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ICON_SM } from '../kit/icons';
import styles from './InPassingNote.module.css';

/** Says at the head of a question's card that the work goes on without an answer. */
export function InPassingNote({ name }: { name: string }) {
  const { t } = useTranslation();
  return (
    <p className={styles.note}>
      <FastForward {...ICON_SM} className={styles.icon} />
      <span>{t('chat.question.inPassing', { name })}</span>
    </p>
  );
}
