import { Check, Mic, Sparkles, TriangleAlert, X } from 'lucide-react';
import { useEffect, useReducer } from 'react';
import { useTranslation } from 'react-i18next';
import { formatElapsed } from '@/features/voice/elapsed';
import { failureText } from '@/features/voice/failureText';
import { polishReason } from '@/features/voice/polishReason';
import { TailLine } from '@/features/voice/TailLine';
import type { VoiceState } from '@/features/voice/voiceState';
import { toLanguage } from '@/i18n';
import { Spinner } from '@/ui/Spinner';
import styles from './Capsule.module.css';
import { type CapsuleModel, EMPTY_CAPSULE, nextCapsule } from './capsuleModel';
import { askShell, type CapsuleAction, onCapsuleState } from './capsuleShell';
import { Waveform } from './Waveform';

const GLYPH = { size: 16, strokeWidth: 1.75, 'aria-hidden': true } as const;

/** The capsule window's page: whatever the shell pushed last. */
export function Capsule() {
  const [model, receive] = useReducer(nextCapsule, EMPTY_CAPSULE);
  useEffect(() => onCapsuleState(receive), []);
  return <CapsuleView model={model} onAction={askShell} />;
}

export function CapsuleView({
  model,
  onAction,
}: {
  model: CapsuleModel;
  onAction: (action: CapsuleAction) => void;
}) {
  const { t } = useTranslation();
  const { state } = model;
  if (!state || state.phase === 'idle') return null;
  // Words that would be lost get the card; a failure with nothing to keep stays a pill.
  if (state.phase === 'failed' && state.text?.trim()) {
    return <FailureCard state={state} onAction={onAction} />;
  }
  // The stage fades a finished pill out; the pill itself only grows in, once.
  return (
    <div className={styles.stage} data-phase={state.phase}>
      <section
        className={styles.pill}
        data-phase={state.phase}
        aria-label={t('voice.capsule.label')}
      >
        <PillContent state={state} levels={model.levels} />
      </section>
    </div>
  );
}

function PillContent({ state, levels }: { state: VoiceState; levels: readonly number[] }) {
  const { t } = useTranslation();
  const reason = polishReason(state.polishError, t);
  switch (state.phase) {
    case 'recording':
      return (
        <>
          <span className={styles.badge} data-tone="live">
            <Mic {...GLYPH} />
          </span>
          <Waveform levels={levels} />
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
      return (
        <>
          <span
            className={styles.badge}
            data-tone={state.phase === 'transcribing' ? 'quiet' : 'work'}
          >
            {state.phase === 'transcribing' ? <Spinner size="small" /> : <Sparkles {...GLYPH} />}
          </span>
          {state.text ? (
            <TailLine key={state.phase} className={styles.text} text={state.text} />
          ) : (
            <span className={styles.waiting}>{label}</span>
          )}
          {state.text && <span className={styles.meta}>{label}</span>}
        </>
      );
    }
    case 'done':
      return (
        <>
          <span className={styles.badge} data-tone="ok">
            <Check {...GLYPH} />
          </span>
          <span className={styles.status}>{t('voice.capsule.pasted')}</span>
          {reason !== null && (
            <span className={styles.tag}>{t('voice.capsule.notPolished', { reason })}</span>
          )}
        </>
      );
    case 'failed':
      return <FailureLine state={state} />;
    default:
      return (
        <>
          <span className={styles.badge} data-tone="quiet">
            <X {...GLYPH} />
          </span>
          <span className={styles.status}>{t('voice.phase.cancelled')}</span>
        </>
      );
  }
}

function FailureLine({ state }: { state: VoiceState }) {
  const { t, i18n } = useTranslation();
  const { title } = failureText(state.failure, t, toLanguage(i18n.language));
  return (
    <>
      <span className={styles.badge} data-tone="warn">
        <TriangleAlert {...GLYPH} />
      </span>
      <span className={styles.failure} title={title}>
        {title}
      </span>
    </>
  );
}

function FailureCard({
  state,
  onAction,
}: {
  state: VoiceState;
  onAction: (action: CapsuleAction) => void;
}) {
  const { t, i18n } = useTranslation();
  const { title, hint } = failureText(state.failure, t, toLanguage(i18n.language));
  return (
    <section className={styles.card} role="alertdialog" aria-label={title}>
      <header className={styles.head}>
        <span className={styles.alert}>
          <TriangleAlert {...GLYPH} />
        </span>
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
