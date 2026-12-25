import { type ReactNode, useEffect, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { ClaudeEngine, ClaudeEngineSetting, ClaudeEngines, InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { InfoTip } from '@/ui/InfoTip';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { SettingsRow } from '@/ui/SettingsGroup';
import { SettingsPart } from '@/ui/SettingsPart';
import { SignInFlow, SignInRow } from '../accounts/settings/providers/SignInRow';
import { useAskedForPart } from '../accounts/settings/providers/useAskedForPart';
import { useInstanceUpdate } from '../accounts/settings/useInstanceUpdate';
import { useEngineSignIn } from './authorizations';
import { EngineMore } from './EngineMore';
import { EngineOutcome } from './EngineOutcome';
import styles from './EngineSettingsGroup.module.css';
import { EngineSteps, UNFOLD_MS } from './EngineSteps';
import { ENGINE_GLYPHS } from './engineGlyphs';
import {
  CLAUDE_ENGINES,
  desktopSignInOf,
  ENGINE_SETTINGS,
  enginesOf,
  resolveEngine,
} from './engineModel';
import { engineStateText, engineWho, openDesktopText } from './engineText';
import { useSignInPlace } from './offers/inPlace';

/**
 * Claude's 「登入」 in an account's settings: which sign-in conversations and 協作 work with, how
 * each of the two stands, and signing in or authorizing right there.
 */
export function EngineSettingsGroup({
  view,
  action,
}: {
  view: InstanceView;
  /** For the end of its heading. */
  action?: ReactNode;
}) {
  const { t } = useTranslation();
  const update = useInstanceUpdate(view);
  const labelId = useId();
  const { id, engine: saved } = view.instance;
  const engines = enginesOf(view.status);
  const setting = update.isPending ? (update.pendingPatch?.engine ?? saved) : saved;
  const inUse = resolveEngine(engines, undefined, setting);
  const part = useAskedForPart('claude', 'signIn');

  return (
    <SettingsPart
      ref={part}
      title={t('accountSettings.provider.signIn')}
      info={
        <InfoTip label={t('engine.aboutLabel')}>
          <p>{t('engine.about.what')}</p>
          <p>{t('engine.about.auto')}</p>
          <p>{t('engine.about.desktop')}</p>
        </InfoTip>
      }
      action={action}
      notice={update.error && <ErrorNotice error={update.error} instanceId={id} />}
    >
      <SettingsRow
        label={t('engine.use')}
        labelId={labelId}
        description={setting === 'auto' ? t(`engine.now.${engines.auto ?? 'nobody'}`) : undefined}
      >
        <SegmentedControl<ClaudeEngineSetting>
          aria-labelledby={labelId}
          value={setting}
          onChange={(engine) => update.apply({ engine })}
          segments={ENGINE_SETTINGS.map((each) => ({
            id: each,
            label: t(`engine.name.${each}`),
          }))}
        />
      </SettingsRow>
      {CLAUDE_ENGINES.map((engine) => (
        <EngineRow
          key={engine}
          view={view}
          engines={engines}
          engine={engine}
          isInUse={engine === inUse && engines[engine].state !== 'signed_out'}
        />
      ))}
    </SettingsPart>
  );
}

/** One engine: whose it is, how it stands, and the one thing to do about it. */
function EngineRow({
  view,
  engines,
  engine,
  isInUse,
}: {
  view: InstanceView;
  engines: ClaudeEngines;
  engine: ClaudeEngine;
  isInUse: boolean;
}) {
  const { t } = useTranslation();
  const signIn = useEngineSignIn(view.instance.id, engine);
  const desktop = useAccountDesktop(view.instance.id);
  const sides = useBothSides(view);
  const state = engines[engine];
  const name = t(`engine.name.${engine}`);
  const who = engineWho(t, state);
  const standing = engineStateText(t, engines, engine);
  const openDesktop = () => sides.beforeDesktop(desktop.open);
  const isDesktop = engine === 'desktop';
  const known = isDesktop ? desktopSignInOf(engines) : undefined;
  const isOneSignIn = isDesktop && engines.isOneSignIn === true;
  const hasFailed =
    signIn.error !== null ||
    (signIn.authorization !== null && !signIn.isRunning && !isWell(signIn.authorization.state));
  useSignInPlace(view.instance.id, signIn.isRunning || hasFailed);

  // The sheet may show only where it starts.
  const outcome = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!hasFailed) return;
    const timer = setTimeout(
      () => outcome.current?.scrollIntoView?.({ block: 'nearest', behavior: 'smooth' }),
      UNFOLD_MS,
    );
    return () => clearTimeout(timer);
  }, [hasFailed]);

  const action =
    state.state === 'ready' || signIn.isRunning || hasFailed ? null : isDesktop &&
      state.state === 'signed_out' ? (
      <Button
        size="small"
        isPending={desktop.busy}
        isDisabled={!desktop.supported}
        onPress={openDesktop}
      >
        {openDesktopText(t, engines)}
      </Button>
    ) : (
      <Button
        size="small"
        variant={isInUse ? 'primary' : 'secondary'}
        isPending={signIn.isStarting}
        onPress={() => signIn.start()}
      >
        {t(isDesktop ? 'engine.action.authorize' : 'engine.action.signInCli')}
      </Button>
    );

  return (
    <SignInRow
      data-engine={engine}
      icon={ENGINE_GLYPHS[engine]}
      name={name}
      tag={isInUse && t('engine.inUse')}
      lines={[who, state.authorizedAs && t('engine.authorizedAs', { email: state.authorizedAs })]}
      state={standing}
      below={
        <>
          {known && <p className={styles.note}>{t(`engine.known.${known}`)}</p>}
          <Collapse isOpen={signIn.isRunning}>
            <SignInFlow>
              <EngineSteps engine={engine} signIn={signIn} onCancel={signIn.cancel} />
            </SignInFlow>
          </Collapse>
          <Collapse isOpen={hasFailed}>
            <div ref={outcome}>
              <SignInFlow>
                <EngineOutcome
                  instance={view.instance.id}
                  engine={engine}
                  signIn={signIn}
                  onOpenDesktop={openDesktop}
                  onCancel={signIn.forget}
                />
              </SignInFlow>
            </div>
          </Collapse>
        </>
      }
    >
      {action}
      {state.state === 'ready' && !isOneSignIn && !signIn.isRunning && (
        <EngineMore view={view} engine={engine} onAgain={signIn.start} />
      )}
    </SignInRow>
  );
}

const isWell = ({ kind }: { kind: string }) => kind === 'done' || kind === 'cancelled';
