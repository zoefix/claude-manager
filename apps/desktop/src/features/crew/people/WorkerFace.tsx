import { type CSSProperties, createContext, type ReactNode, useContext } from 'react';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { useHostAgents, useInstances } from '@/ipc/queries';
import type { TeamMemberRef } from '@/ipc/types';
import { Avatar } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import { accountOf, hasSeveralProviders, providerOfWorker } from '../model/workers';
import { AgentGlyph } from './AgentGlyph';
import styles from './WorkerFace.module.css';

/** How an account or agent stands, as the small dot on its face says. */
export type FaceDot = 'ready' | 'working' | 'resting' | 'unavailable';

const AreMarked = createContext(false);

/**
 * Around the faces of `workers`, a project's cards or a list to choose from: where those are of
 * several providers, each account's face shows whose agent it is; else none does.
 */
export function FacesTogether({
  workers,
  children,
}: {
  workers: readonly { worker: TeamMemberRef }[];
  children: ReactNode;
}) {
  return <AreMarked.Provider value={hasSeveralProviders(workers)}>{children}</AreMarked.Provider>;
}

/**
 * Who does a card's work: an account's avatar, marked where others stand by it (`FacesTogether`),
 * or an agent's app icon. Decorative: the name sits beside it.
 */
export function WorkerFace({
  worker,
  name,
  size = 16,
  dot,
  className,
}: {
  worker: TeamMemberRef;
  name: string;
  /** In pixels. */
  size?: number;
  dot?: FaceDot;
  className?: string;
}) {
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  const account = accountOf(worker);
  const provider = providerOfWorker(worker);
  const isMarked = useContext(AreMarked);
  let face: ReactNode;
  if (account) {
    const view = instances?.find((each) => each.instance.id === account);
    face = view ? (
      <AccountAvatar instance={view.instance} className={styles.part} />
    ) : (
      <Avatar name={name} color="graphite" className={styles.part} />
    );
  } else {
    const agent = 'agent' in worker ? agents?.find((each) => each.id === worker.agent) : undefined;
    face = <AgentGlyph kind={agent?.kind ?? null} cli={agent?.cli} className={styles.part} />;
  }
  return (
    <span
      className={classNames(styles.face, className)}
      style={{ '--_face': `${size}px` } as CSSProperties}
      aria-hidden="true"
    >
      {face}
      {isMarked && provider && (
        <span className={styles.mark}>
          <ProviderIcon provider={provider} isTinted />
        </span>
      )}
      {dot && <span className={styles.dot} data-dot={dot} />}
    </span>
  );
}
