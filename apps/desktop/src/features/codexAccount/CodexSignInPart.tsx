import { CircleUser, KeyRound } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { SignInFlow, SignInRow } from '@/features/accounts/settings/providers/SignInRow';
import type { InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { SettingsPart } from '@/ui/SettingsPart';
import { AboutCodex } from './AboutCodex';
import { CodexSignInFailure } from './CodexSignInFailure';
import { CodexSteps } from './CodexSteps';
import { awaitsCodexSignIn, codexStage, codexStatusOf } from './codexModel';
import { planName } from './codexText';
import type { CodexSignInFlow } from './useCodexSignIn';

/** Whose sign-in Codex works with, and signing in right there. */
export function CodexSignInPart({
  view,
  signIn,
  action,
}: {
  view: InstanceView;
  signIn: CodexSignInFlow;
  action?: ReactNode;
}) {
  const { t } = useTranslation();
  const stage = codexStage(view);
  const { signIn: known } = codexStatusOf(view);
  const isKey = known.kind === 'signedIn' && known.isKey === true;
  const email = known.kind === 'signedIn' || known.kind === 'ended' ? known.email : undefined;
  const plan = known.kind === 'signedIn' && known.plan ? planName(known.plan) : undefined;
  const isSigningIn = signIn.step !== null;
  const canSignIn = awaitsCodexSignIn(view);
  const isReady = canSignIn || stage === 'signedIn';
  const who = [email, plan].filter(Boolean).join(' · ');
  const nobody = known.kind === 'leftBehind' ? 'leftBehind' : isReady ? null : 'with.later';
  return (
    <SettingsPart
      title={t('accountSettings.provider.signIn')}
      info={<AboutCodex />}
      action={action}
    >
      <SignInRow
        icon={isKey ? KeyRound : CircleUser}
        name={t(`codex.account.with.${isKey ? 'key' : 'chatgpt'}`)}
        lines={[who || (nobody && t(`codex.account.${nobody}`))]}
        state={
          stage === 'signedIn' ? { text: t('codex.account.state.signedIn'), tone: 'ok' } : null
        }
        below={
          <>
            <Collapse isOpen={isSigningIn}>
              <SignInFlow>
                <CodexSteps view={view} signIn={signIn} onCancel={signIn.cancel} />
              </SignInFlow>
            </Collapse>
            {/* While it does not start, that is what a sign-in failed for: said once, below. */}
            <Collapse isOpen={signIn.error !== null && stage !== 'down'}>
              <SignInFlow>
                <CodexSignInFailure view={view} signIn={signIn} onCancel={signIn.cancel} />
              </SignInFlow>
            </Collapse>
          </>
        }
      >
        {canSignIn && !isSigningIn && !signIn.error && (
          <Button
            size="small"
            variant={stage === 'unsure' ? 'secondary' : 'primary'}
            onPress={() => signIn.start('browser')}
          >
            {t(stage === 'ended' ? 'codex.account.signIn.again' : 'codex.account.signIn.button')}
          </Button>
        )}
      </SignInRow>
    </SettingsPart>
  );
}
