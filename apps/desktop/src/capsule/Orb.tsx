import { Check, X } from 'lucide-react';
import type { Ref } from 'react';
import styles from './Capsule.module.css';

export type OrbTone = 'live' | 'ok' | 'quiet' | 'warn';

const GLYPH = { size: 15, strokeWidth: 2.4, 'aria-hidden': true } as const;

/**
 * Where the aura draws its orb. The page only keeps its place and lays the phase's glyph over
 * it; without WebGL it paints a still orb of its own.
 */
export function Orb({ tone, ref }: { tone: OrbTone; ref?: Ref<HTMLSpanElement> }) {
  return (
    <span ref={ref} className={styles.orb} data-tone={tone}>
      {tone === 'ok' && <Check {...GLYPH} />}
      {tone === 'quiet' && <X {...GLYPH} />}
      {tone === 'warn' && <Exclamation />}
    </span>
  );
}

function Exclamation() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 6.5v7.5" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" />
      <circle cx="12" cy="18" r="1.6" fill="currentColor" />
    </svg>
  );
}
