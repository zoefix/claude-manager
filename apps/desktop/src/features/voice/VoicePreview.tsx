import { useTranslation } from 'react-i18next';
import { formatElapsed } from './elapsed';
import { MicLevel } from './MicLevel';
import { TailLine } from './TailLine';
import styles from './VoicePreview.module.css';
import { useVoiceSession } from './voiceSession';

const LABELS = {
  recording: 'voice.phase.recording',
  transcribing: 'voice.phase.transcribing',
  polishing: 'voice.phase.polishing',
  inserting: 'voice.phase.inserting',
} as const;

/**
 * What a session into a message box has heard so far: above the box that will take it, or, with
 * no such box on the page, near the window's bottom edge with the voice's level in it, as the
 * box's microphone would show it. Screen readers hear the steps instead.
 */
export function VoicePreview({ placement }: { placement: 'box' | 'window' }) {
  const { t } = useTranslation();
  const phase = useVoiceSession((store) => store.state.phase);
  const text = useVoiceSession((store) => store.state.text);
  const seconds = useVoiceSession((store) => Math.floor(store.state.elapsedMs / 1000));
  const level = useVoiceSession((store) => store.state.level);
  const elapsedMs = useVoiceSession((store) => store.state.elapsedMs);
  if (!(phase in LABELS)) return null;
  const label = t(LABELS[phase as keyof typeof LABELS]);
  const isLevelShown = placement === 'window' && phase === 'recording';
  return (
    <div
      className={styles.preview}
      data-phase={phase}
      data-placement={placement}
      aria-hidden="true"
    >
      <span className={styles.status}>
        {isLevelShown ? (
          <span className={styles.level}>
            <MicLevel level={level} elapsedMs={elapsedMs} />
          </span>
        ) : (
          <span className={styles.dot} />
        )}
        {label}
        {phase === 'recording' && (
          <span className={styles.time}>{formatElapsed(seconds * 1000)}</span>
        )}
      </span>
      {text && <TailLine className={styles.text} text={text} />}
      <span className={styles.hint}>{t('voice.escCancel')}</span>
    </div>
  );
}
