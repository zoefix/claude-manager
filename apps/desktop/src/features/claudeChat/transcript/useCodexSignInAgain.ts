import { useContext, useEffect, useState } from 'react';
import { useDialogs } from '@/app/dialogs';
import { codexStage, codexStatusOf, isSignedOutStage } from '@/features/codexAccount/codexModel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstanceBySlot } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { ReadOnlyContext } from '../stopped/readOnly';
import type { SignInAgain } from './useSignInAgain';

/** What came of looking at the sign-in since the failure; null while nobody has. */
type Look = 'read' | 'failed' | null;

/** Before somebody looked, not knowing is no reason to send anyone away. */
function isSignedOut(view: InstanceView, look: Look): boolean {
  const stage = codexStage(view);
  return isSignedOutStage(stage) || (stage === 'unsure' && look !== null);
}

/**
 * `useSignInAgain` with Codex, whose sign-in is the account's own, for all its conversations at
 * once: Claude's says nothing of it.
 */
export function useCodexSignInAgain(
  tabId: string | undefined,
  isLast: boolean,
): SignInAgain | null {
  const client = useDaemon();
  const dialogs = useDialogs();
  const isReadOnly = useContext(ReadOnlyContext);
  const slot = useTerminalStore((state) => (tabId ? state.tabs[tabId]?.slot : undefined));
  const view = useInstanceBySlot(slot ?? -1);
  const [look, setLook] = useState<Look>(null);
  const [wasOut, setWasOut] = useState(false);
  const instance = isReadOnly ? undefined : view?.instance.id;
  const isOut = view !== undefined && isSignedOut(view, look);

  // What is known of the sign-in may be older than the failure.
  useEffect(() => {
    if (!instance || !isLast) return;
    let isCurrent = true;
    client
      .call('codex.refresh', { instance })
      .then(() => {
        if (isCurrent) setLook('read');
      })
      .catch(() => {
        if (isCurrent) setLook('failed');
      });
    return () => {
      isCurrent = false;
    };
  }, [client, instance, isLast]);
  useEffect(() => {
    if (isOut) setWasOut(true);
  }, [isOut]);

  if (!instance || !view) return null;
  const { signIn } = codexStatusOf(view);
  const isIn = signIn.kind === 'signedIn';
  // Codex goes on naming a key that OpenAI refuses: only signing in puts something in its place.
  const isRefusedKey = isIn && signIn.isKey && isLast && !wasOut;
  // It could not be looked at: signing in finds out how it stands, and puts right what does not.
  const isUnknown = look === 'failed' && isLast && !wasOut;
  const isNeeded = isOut || isRefusedKey || isUnknown;
  return {
    isNeeded,
    isReady: isIn && !isNeeded && (!isLast || wasOut || look === 'read'),
    signIn: () =>
      dialogs.open({
        kind: 'codexSignIn',
        instanceId: instance,
        onDone: () => setLook('read'),
      }),
  };
}
