import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { VoiceState } from '@/features/voice/voiceState';
import { faceOf } from './capsuleModel';

/** As long as the outgoing face takes to fade (Capsule.module.css, `[data-outgoing]`). */
const OUTGOING_MS = 240;

/**
 * The last state of a face that just gave way to another face of the same session, while it
 * fades out under the new one. A new session starts clean: the capsule is born again.
 */
export function useOutgoing(state: VoiceState | null): VoiceState | null {
  const [outgoing, setOutgoing] = useState<VoiceState | null>(null);
  const previous = useRef<VoiceState | null>(state);
  const timer = useRef(0);

  useLayoutEffect(() => {
    const before = previous.current;
    previous.current = state;
    if (!before || !state || before.session !== state.session) {
      setOutgoing(null);
      return;
    }
    if (faceOf(before) === faceOf(state)) return;
    setOutgoing(before);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setOutgoing(null), OUTGOING_MS);
  }, [state]);

  useEffect(() => () => window.clearTimeout(timer.current), []);
  return outgoing;
}
