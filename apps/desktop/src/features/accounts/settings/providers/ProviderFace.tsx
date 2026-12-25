import type { ReactNode } from 'react';
import { ProviderTile } from '@/features/claudeChat/ProviderTile';
import type { Provider } from '@/ipc/types';
import { StatusDot } from '@/ui/StatusDot';
import styles from './ProviderFace.module.css';
import type { ProviderStanding } from './providerStanding';

/**
 * One agent of an account at a glance: its mark, its name, and as much as there is to say of how it
 * stands and who is signed in.
 */
export function ProviderFace({
  provider,
  name,
  standing: { state, detail, way } = {},
  detailId,
  isLive = false,
}: {
  provider: Provider;
  name: ReactNode;
  standing?: Partial<ProviderStanding>;
  detailId?: string;
  /** Has a screen reader hear how it stands as that changes. */
  isLive?: boolean;
}) {
  return (
    <span className={styles.face} data-lines={detail ? 2 : 1}>
      <ProviderTile provider={provider} />
      <span className={styles.name}>{name}</span>
      {state && (
        <span className={styles.state} data-tone={state.tone} role={isLive ? 'status' : undefined}>
          <StatusDot tone={state.tone} size="small" />
          <span className={styles.word}>{state.text}</span>
          {state.percent !== undefined && (
            <span className={styles.percent} aria-hidden="true">
              {state.percent}%
            </span>
          )}
        </span>
      )}
      {detail && (
        <span id={detailId} className={styles.detail} title={detail}>
          <span className={styles.who}>{detail}</span>
          {way && ' · '}
          {way && <span className={styles.way}>{way}</span>}
        </span>
      )}
    </span>
  );
}
