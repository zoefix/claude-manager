import { ShieldCheck } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { TalkButton } from '../ui/TalkButton';
import type { VerifierBalance } from './balance';
import styles from './VerifierHint.module.css';

/** Under a lineup: one verifier for every 2–4 working members, and a way to add one. */
export function VerifierHint({
  balance,
  onAdd,
}: {
  balance: VerifierBalance;
  /** Absent where the lineup cannot be changed. */
  onAdd?: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const { kind, working, min } = balance;
  return (
    <p className={styles.hint}>
      <ShieldCheck className={styles.icon} aria-hidden="true" />
      <span className={styles.words}>{t(`crew.verify.hint.${kind}`, { working, min })}</span>
      {onAdd && kind !== 'fewer' && (
        <TalkButton variant="link" size="small" className={styles.add} onPress={onAdd}>
          {t('crew.verify.hint.addButton')}
        </TalkButton>
      )}
    </p>
  );
}
