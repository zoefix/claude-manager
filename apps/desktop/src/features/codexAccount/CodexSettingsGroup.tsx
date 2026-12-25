import { useEffect } from 'react';
import { useAskedForProvider } from '@/features/accounts/accountSettingsNavigation';
import type { ProviderSettingsProps } from '@/features/accounts/settings/providers/providerSettings';
import { CodexSignInPart } from './CodexSignInPart';
import { CodexVersionPart } from './CodexVersionPart';
import { codexStage, isComingUp } from './codexModel';
import { useCodexSignIn } from './useCodexSignIn';
import { useKeptFocus } from './useKeptFocus';

/** Codex in an account's settings: who is signed in to it, and how its installation goes. */
export function CodexSettingsGroup({ view, head, action }: ProviderSettingsProps) {
  const signIn = useCodexSignIn(view);
  const kept = useKeptFocus<HTMLDivElement>(
    [codexStage(view), isComingUp(view), signIn.way, signIn.step?.kind, signIn.error !== null].join(
      ' ',
    ),
  );
  const { focusNext } = kept;
  const card = kept.props.ref;
  const asked = useAskedForProvider();
  // Before it can be signed in to, what is to be done stands further down.
  const isAskedFor = asked?.provider === 'codex' && asked.part === 'signIn';
  useEffect(() => {
    if (!isAskedFor) return;
    card.current?.scrollIntoView({ block: 'center' });
    focusNext();
  }, [isAskedFor, card, focusNext]);
  return (
    <div {...kept.props}>
      {head}
      <CodexSignInPart view={view} signIn={signIn} action={action} />
      <CodexVersionPart view={view} signIn={signIn} />
    </div>
  );
}
