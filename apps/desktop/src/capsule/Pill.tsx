import { useTranslation } from 'react-i18next';
import { formatElapsed } from '@/features/voice/elapsed';
import { failureText } from '@/features/voice/failureText';
import { polishReason } from '@/features/voice/polishReason';
import { TailLine } from '@/features/voice/TailLine';
import type { VoiceState } from '@/features/voice/voiceState';
import { toLanguage } from '@/i18n';
import type { SurfaceParts } from './aura/useAura';
import styles from './Capsule.module.css';
import { Orb } from './Orb';

/** The capsule as a pill: the orb, then what this phase says. */
export function Pill({
  state,
  parts,
  isOutgoing,
}: {
  state: VoiceState;
  parts: SurfaceParts;
  isOutgoing: boolean;
}) {
  const { t } = useTranslation();
  return (
    <section
      ref={parts.section}
      className={styles.pill}
      data-phase={state.phase}
      data-outgoing={isOutgoing || undefined}
      aria-label={isOutgoing ? undefined : t('voice.capsule.label')}
      aria-hidden={isOutgoing || undefined}
      inert={isOutgoing || undefined}
    >
      <PillContent state={state} parts={parts} />
    </section>
  );
}

function PillContent({ state, parts }: { state: VoiceState; parts: SurfaceParts }) {
  const { t, i18n } = useTranslation();
  switch (state.phase) {
    case 'recording':
      return (
        <>
          <Orb ref={parts.orb} tone="live" />
          <span ref={parts.wave} className={styles.wave} aria-hidden="true">
            <span className={styles.stillWave} style={{ opacity: 0.35 + 0.65 * state.level }} />
          </span>
          <span className={styles.meta}>
            <span className={styles.time}>{formatElapsed(state.elapsedMs)}</span>
            <span className={styles.rule} />
            <span>{t('voice.escCancel')}</span>
          </span>
        </>
      );
    case 'transcribing':
    case 'polishing':
    case 'inserting': {
      const label = t(`voice.phase.${state.phase}`);
      const isThinking = state.phase !== 'transcribing';
      return (
        <>
          <Orb ref={parts.orb} tone="live" />
          {state.text ? (
            <TailLine className={styles.text} text={state.text} />
          ) : (
            <span className={styles.waiting} data-shimmer={isThinking || undefined}>
              {label}
            </span>
          )}
          {state.text && (
            <span className={styles.label} data-shimmer={isThinking || undefined}>
              {label}
            </span>
          )}
        </>
      );
    }
    case 'done': {
      const reason = polishReason(state.polishError, t);
      return (
        <>
          <Orb ref={parts.orb} tone="ok" />
          <span className={styles.status}>{t('voice.capsule.pasted')}</span>
          {reason !== null && (
            <span className={styles.tag}>{t('voice.capsule.notPolished', { reason })}</span>
          )}
        </>
      );
    }
    case 'failed': {
      const { title } = failureText(state.failure, t, toLanguage(i18n.language));
      return (
        <>
          <Orb ref={parts.orb} tone="warn" />
          <span className={styles.failure} title={title}>
            {title}
          </span>
        </>
      );
    }
    default:
      return (
        <>
          <Orb ref={parts.orb} tone="quiet" />
          <span className={styles.status}>{t('voice.phase.cancelled')}</span>
        </>
      );
  }
}
