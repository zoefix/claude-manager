import { useTranslation } from 'react-i18next';
import { failureText } from '@/features/voice/failureText';
import type { VoiceState } from '@/features/voice/voiceState';
import { toLanguage } from '@/i18n';
import type { SurfaceParts } from './aura/useAura';
import styles from './Capsule.module.css';
import type { CapsuleAction } from './capsuleShell';
import { Orb } from './Orb';

/** The failure card: what happened, the words that would otherwise be lost, and two buttons. */
export function FailureCard({
  state,
  parts,
  isOutgoing,
  onAction,
}: {
  state: VoiceState;
  parts: SurfaceParts;
  isOutgoing: boolean;
  onAction: (action: CapsuleAction) => void;
}) {
  const { t, i18n } = useTranslation();
  const { title, hint } = failureText(state.failure, t, toLanguage(i18n.language));
  return (
    <section
      ref={parts.section}
      className={styles.card}
      role={isOutgoing ? undefined : 'alertdialog'}
      aria-label={isOutgoing ? undefined : title}
      aria-hidden={isOutgoing || undefined}
      inert={isOutgoing || undefined}
      data-outgoing={isOutgoing || undefined}
    >
      <header className={styles.head}>
        <Orb ref={parts.orb} tone="warn" />
        <span className={styles.titles}>
          <span className={styles.title}>{title}</span>
          {hint && <span className={styles.hint}>{hint}</span>}
        </span>
      </header>
      <div className={styles.result}>{state.text}</div>
      <footer className={styles.actions}>
        <button type="button" className={styles.button} onClick={() => onAction('dismiss')}>
          {t('voice.capsule.close')}
        </button>
        <button
          type="button"
          className={styles.button}
          data-primary
          onClick={() => onAction('copy')}
        >
          {t('voice.capsule.copy')}
        </button>
      </footer>
    </section>
  );
}
