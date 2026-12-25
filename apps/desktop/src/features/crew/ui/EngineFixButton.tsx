import type { ComponentType, ReactNode } from 'react';
import { Button } from 'react-aria-components';
import { useInstanceById } from '@/ipc/queries';
import type { ClaudeEngine, InstanceView, Provider, TeamMemberRef } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { accountOf, providerOfWorker } from '../model/workers';
import { type EngineFix, useCodexFix, useEngineFix } from '../useEngineFix';
import styles from './EngineFixButton.module.css';
import { TalkButton } from './TalkButton';

interface LookProps {
  /** `pill` sits in a line; `primary` is the way on of a panel. */
  look?: 'pill' | 'primary';
  className?: string;
  /** In its place when the account needs nothing it knows of. */
  fallback?: ReactNode;
}

interface FixProps extends LookProps {
  /** The sign-in an account's Claude works with; its Codex has only one. */
  engine: ClaudeEngine;
  onDone?: () => void;
}

/** What the person does once before a member's account can work: 授權, or a sign-in. */
export function EngineFixButton({ worker, ...props }: FixProps & { worker: TeamMemberRef }) {
  const view = useInstanceById(accountOf(worker));
  const provider = providerOfWorker(worker);
  if (!view || !provider) return null;
  const Fix = FIXES[provider];
  return <Fix {...props} view={view} />;
}

type ViewProps = FixProps & { view: InstanceView };

function ClaudeFix({ view, engine, onDone, ...look }: ViewProps) {
  return <FixButton {...look} fix={useEngineFix(view, engine, onDone)} />;
}

function CodexFix({ view, engine: _engine, onDone, ...look }: ViewProps) {
  return <FixButton {...look} fix={useCodexFix(view, onDone)} />;
}

const FIXES: Record<Provider, ComponentType<ViewProps>> = { claude: ClaudeFix, codex: CodexFix };

function FixButton({
  fix,
  look = 'pill',
  className,
  fallback = null,
}: LookProps & { fix: EngineFix | null }) {
  if (!fix) return fallback;
  if (look === 'primary') {
    return (
      <TalkButton variant="primary" aria-label={fix.name} className={className} onPress={fix.run}>
        {fix.label}
      </TalkButton>
    );
  }
  return (
    <Button
      className={classNames(styles.pill, className)}
      data-no-drag=""
      aria-label={fix.name}
      onPress={fix.run}
    >
      {fix.label}
    </Button>
  );
}
