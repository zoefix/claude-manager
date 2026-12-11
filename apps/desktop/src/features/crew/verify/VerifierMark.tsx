import { ShieldCheck } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import styles from './VerifierMark.module.css';

/** A verifier card's small mark beside its name. */
export function VerifierMark({
  isLabelled = false,
  className,
}: {
  /** What it is on says it is a verifier already: only the eye reads the mark. */
  isLabelled?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <span
      className={classNames(styles.mark, className)}
      title={t('crew.verify.card.markTip')}
      aria-hidden={isLabelled || undefined}
    >
      <ShieldCheck aria-hidden="true" />
      <span className={styles.text}>{t('crew.verify.card.mark')}</span>
    </span>
  );
}
