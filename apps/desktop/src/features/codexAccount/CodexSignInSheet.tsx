import { CircleCheck } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { CodexSignInRequest } from '@/app/dialogs';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { CodexSignInFailure } from './CodexSignInFailure';
import styles from './CodexSignInSheet.module.css';
import { CodexSteps } from './CodexSteps';
import { codexStage, codexStatusOf } from './codexModel';
import { codexWho } from './codexText';
import { useCodexSignIn } from './useCodexSignIn';
import { useKeptFocus } from './useKeptFocus';

/** Long enough to read that it went well. */
const DONE_MS = 1200;

/**
 * Signing an account's Codex in, asked for anywhere else than in its settings: its card, or a
 * conversation that could not open. It starts at once, and goes once it is done.
 */
export function CodexSignInSheet({ instanceId, ...props }: ModalProps & CodexSignInRequest) {
  const view = useInstanceById(instanceId);
  return view ? <SignInSheet {...props} view={view} /> : null;
}

function SignInSheet({
  view,
  onDone,
  isOpen,
  onOpenChange,
}: ModalProps & Omit<CodexSignInRequest, 'instanceId'> & { view: InstanceView }) {
  const { t } = useTranslation();
  const signIn = useCodexSignIn(view);
  const { way, step, error, isStopped, start } = signIn;
  const isRunning = step !== null;
  const who = codexWho(t, codexStatusOf(view).signIn);

  // Asked for by opening it; one under way goes on.
  const isAsked = useRef(false);
  useEffect(() => {
    if (isAsked.current || !isOpen) return;
    isAsked.current = true;
    if (!isRunning) start('browser');
  }, [isOpen, isRunning, start]);

  const wasRunning = useRef(false);
  if (isRunning) wasRunning.current = true;
  const isDone = wasRunning.current && !isRunning && !error && codexStage(view) === 'signedIn';
  // Heard once, though closing it brings new handlers.
  const finished = useRef({ onDone, onOpenChange });
  finished.current = { onDone, onOpenChange };
  useEffect(() => {
    if (!isDone) return;
    finished.current.onDone?.();
    const timer = setTimeout(() => finished.current.onOpenChange(false), DONE_MS);
    return () => clearTimeout(timer);
  }, [isDone]);

  const kept = useKeptFocus<HTMLDivElement>([way, step?.kind, error !== null].join(' '));
  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      size="small"
      // A click beside it must not lose the page someone is signing in on.
      isDismissable={false}
      leading={<AccountAvatar instance={view.instance} size="medium" />}
      title={t('codex.account.signIn.title', { name: view.instance.name })}
      description={!isDone && who ? <span className={styles.who}>{who}</span> : undefined}
    >
      {(close) => {
        const cancel = () => {
          signIn.cancel();
          close();
        };
        return (
          <div {...kept.props} className={styles.body}>
            {isDone ? (
              <p className={styles.done} role="status">
                <CircleCheck aria-hidden="true" />
                <span className={styles.doneTitle}>{t('engine.auth.doneCli')}</span>
                {who && <span className={styles.doneWho}>{who}</span>}
              </p>
            ) : isRunning ? (
              <CodexSteps view={view} signIn={signIn} onCancel={cancel} />
            ) : error ? (
              <CodexSignInFailure view={view} signIn={signIn} onCancel={cancel} />
            ) : isStopped ? (
              <div role="alert">
                <InlineError
                  tone="warn"
                  title={t('codex.account.signIn.stopped')}
                  actions={
                    <Button size="small" variant="primary" onPress={() => start(way)}>
                      {t('codex.account.signIn.again')}
                    </Button>
                  }
                />
              </div>
            ) : (
              <div className={styles.starting}>
                <Spinner />
              </div>
            )}
          </div>
        );
      }}
    </Sheet>
  );
}
