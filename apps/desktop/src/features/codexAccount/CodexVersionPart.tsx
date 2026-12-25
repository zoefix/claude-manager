import { useTranslation } from 'react-i18next';
import { useAskedForPart } from '@/features/accounts/settings/providers/useAskedForPart';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import type { InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { ProgressBar } from '@/ui/ProgressBar';
import { SettingsRow } from '@/ui/SettingsGroup';
import { SettingsPart } from '@/ui/SettingsPart';
import { CodexStartFailure } from './CodexStartFailure';
import styles from './CodexVersionPart.module.css';
import { codexStage, codexStatusOf, isComingUp } from './codexModel';
import { codexSetupErrorText, othersText } from './codexText';
import type { CodexSignInFlow } from './useCodexSignIn';

/**
 * Which Codex is installed, and how that goes until it is there. An installation that failed, or
 * one that does not start, says so here, with what helps.
 */
export function CodexVersionPart({
  view,
  signIn,
}: {
  view: InstanceView;
  signIn: CodexSignInFlow;
}) {
  const { t } = useTranslation();
  const actions = useAccountActions(view);
  const again = useInstanceMutation('instance.addProvider');
  const part = useAskedForPart('codex', 'version');
  const { id } = view.instance;
  const stage = codexStage(view);
  const { setup, version, signIn: known } = codexStatusOf(view);
  // Waiting for an account that runs is only the moment before it begins.
  const isPreparing = stage === 'waiting' && isComingUp(view);
  const isInstalling = stage === 'installing' || isPreparing;
  const isWaiting = stage === 'waiting' && !isInstalling;
  const percent = setup.kind === 'installing' ? setup.percent : undefined;
  const meanwhile = othersText(t, view, 'codex.account.setup.meanwhile');
  if (!version && !isInstalling && !isWaiting && setup.kind !== 'failed') return null;
  return (
    <SettingsPart ref={part} title={t('accountSettings.provider.version')}>
      {isWaiting && (
        <SettingsRow
          label={t('codex.account.setup.waiting')}
          description={t(
            `codex.account.setup.${known.kind === 'leftBehind' ? 'thenSignIn' : 'nextStart'}`,
          )}
        >
          <Button size="small" isDisabled={!actions.canStart} onPress={actions.startSandbox}>
            {t('codex.account.setup.startNow')}
          </Button>
        </SettingsRow>
      )}
      <Collapse isOpen={isInstalling}>
        <SettingsRow>
          <div className={styles.progress}>
            <p className={styles.doing}>
              <span>{t(`codex.account.setup.${isPreparing ? 'preparing' : 'installing'}`)}</span>
              {percent !== undefined && (
                <span className={styles.percent} aria-hidden="true">
                  {percent}%
                </span>
              )}
            </p>
            <ProgressBar
              aria-label={t('codex.account.setup.progress')}
              value={percent}
              isIndeterminate={percent === undefined}
            />
            {meanwhile && <p className={styles.meanwhile}>{meanwhile}</p>}
          </div>
        </SettingsRow>
      </Collapse>
      <Collapse isOpen={setup.kind === 'failed'}>
        <div className={styles.failure}>
          {setup.kind === 'failed' &&
            (stage === 'down' ? (
              <CodexStartFailure view={view} error={setup.error} signIn={signIn} />
            ) : (
              <div role="alert">
                <InlineError
                  title={t('codex.account.setup.failed')}
                  hint={codexSetupErrorText(setup.error, view)}
                  details={{
                    code: setup.error.code,
                    message: setup.error.message,
                    detail: setup.error.params?.detail,
                  }}
                  actions={
                    <Button
                      size="small"
                      variant="primary"
                      isPending={again.isPending}
                      onPress={() => again.mutate({ instance: id, provider: 'codex' })}
                    >
                      {t('codex.account.setup.again')}
                    </Button>
                  }
                />
              </div>
            ))}
          {again.error && <ErrorNotice error={toApiError(again.error)} instanceId={id} />}
        </div>
      </Collapse>
      {version && (
        <SettingsRow label={t('accountSettings.claudeVersion.installed')}>
          <span className={styles.installed}>{version}</span>
        </SettingsRow>
      )}
    </SettingsPart>
  );
}
