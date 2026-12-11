import { useEffect, useLayoutEffect, useReducer, useRef } from 'react';
import { IDLE_STATE, type VoiceState } from '@/features/voice/voiceState';
import { AuraContext, type SurfaceParts, useAuraEngine, useAuraLayout } from './aura/useAura';
import styles from './Capsule.module.css';
import {
  type CapsuleModel,
  EMPTY_CAPSULE,
  faceOf,
  isCard,
  leavingOf,
  nextCapsule,
} from './capsuleModel';
import { askShell, type CapsuleAction, onCapsuleState } from './capsuleShell';
import { FailureCard } from './FailureCard';
import { Pill } from './Pill';
import { useOutgoing } from './useOutgoing';

/**
 * The capsule window's page: whatever the shell pushed last, over the aura that lights it. The
 * canvas stays for the window's life, so each recording starts drawing on its first frame.
 */
export function Capsule() {
  const [model, receive] = useReducer(nextCapsule, EMPTY_CAPSULE);
  useEffect(() => onCapsuleState(receive), []);
  const stage = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const { engine, isFlat } = useAuraEngine(stage, canvas);

  const state = model.state ?? IDLE_STATE;
  const leaving = leavingOf(state);
  const { session, phase, level } = state;
  const delay = leaving?.delay;
  const duration = leaving?.duration;
  // After the surfaces have measured themselves (children's layout effects run first).
  useLayoutEffect(() => {
    const leaves = delay !== undefined && duration !== undefined ? { delay, duration } : null;
    engine?.setInput({ session, phase, level, leaving: leaves });
  }, [engine, session, phase, level, delay, duration]);

  return (
    <div ref={stage} className={styles.stage} data-flat={isFlat || undefined}>
      <canvas ref={canvas} className={styles.aura} />
      <AuraContext.Provider value={engine}>
        <CapsuleView model={model} onAction={askShell} />
      </AuraContext.Provider>
    </div>
  );
}

export function CapsuleView({
  model,
  onAction,
}: {
  model: CapsuleModel;
  onAction: (action: CapsuleAction) => void;
}) {
  const shown = model.state && model.state.phase !== 'idle' ? model.state : null;
  const outgoing = useOutgoing(shown);
  if (!shown) return null;
  return (
    <div className={styles.clip}>
      {outgoing && <Surface state={outgoing} onAction={onAction} isOutgoing />}
      <Surface
        key={`${shown.session}:${faceOf(shown)}`}
        state={shown}
        onAction={onAction}
        isOutgoing={false}
      />
    </div>
  );
}

function Surface({
  state,
  onAction,
  isOutgoing,
}: {
  state: VoiceState;
  onAction: (action: CapsuleAction) => void;
  isOutgoing: boolean;
}) {
  const parts: SurfaceParts = {
    section: useRef<HTMLElement>(null),
    orb: useRef<HTMLElement>(null),
    wave: useRef<HTMLElement>(null),
  };
  useAuraLayout(parts, state.session, !isOutgoing);
  return isCard(state) ? (
    <FailureCard state={state} parts={parts} isOutgoing={isOutgoing} onAction={onAction} />
  ) : (
    <Pill state={state} parts={parts} isOutgoing={isOutgoing} />
  );
}
