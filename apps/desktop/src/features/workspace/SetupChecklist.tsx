import { SquareTerminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { accountSetup } from '@/features/accounts/accountSetup';
import { isProxyHidden } from '@/features/accounts/hiddenProxy';
import { defaultProvider, programName } from '@/features/claudeChat/provider';
import { useProxy, useTraffic } from '@/ipc/queries';
import type { InstanceView, SetupState, SetupStep } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { ProgressBar } from '@/ui/ProgressBar';
import styles from './SetupChecklist.module.css';
import { SetupDownload } from './SetupDownload';
import { StartupPanel, type StartupStep, stepStatus } from './StartupPanel';
import { useStepDownload } from './useStepDownload';

/** Google Chrome installs in the background after these. */
const SETUP_STEPS = ['system', 'packages', 'agent'] as const;
/** The program of the agent the account goes by. */
const AGENT_STEP = 2;
const STEP_INDEX: Record<SetupStep, number> = { system: 0, packages: 1, claudeCode: AGENT_STEP };

/** The step setup is on; a failed attempt starts over from the first one when it retries. */
export function setupStepIndex(setup: SetupState | undefined): number {
  if (setup?.kind === 'running') return STEP_INDEX[setup.step];
  return setup?.kind === 'done' ? SETUP_STEPS.length : 0;
}

interface SetupChecklistProps {
  view: InstanceView;
  /** Opens a shell tab, which works while setup runs. */
  onOpenShell?: () => void;
}

/** The account's first-time setup, while a conversation with the agent it ends with waits. */
export function SetupChecklist({ view, onOpenShell }: SetupChecklistProps) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const proxy = useProxy(view.instance.proxyId);
  const traffic = useTraffic(view.instance.id);
  const { setup, proxyHealth } = view.status;
  const left = accountSetup(view.instance, view.status);
  const program = programName(defaultProvider(view.instance));
  // Claude Code is one of Linux's own steps; any other agent comes once those are done.
  const isAtAgent = left !== null && (setup === undefined || setup.kind === 'done');
  const current = isAtAgent ? AGENT_STEP : setupStepIndex(setup);
  const download = useStepDownload(setup, traffic);
  const attempt = download?.progress?.attempt ?? 1;
  const steps: StartupStep[] = [
    { id: 'linux', label: t('setup.linuxStarted'), status: 'done' },
    ...SETUP_STEPS.map((step, index): StartupStep => {
      const label = t(`setup.step.${step}`, { program });
      const isDownloading = download !== null && STEP_INDEX[download.step] === index;
      const percent = index === AGENT_STEP ? left?.percent : undefined;
      const measured = percent !== undefined && (
        <ProgressBar value={percent} aria-label={label} detail={`${percent}%`} />
      );
      return {
        id: step,
        label,
        status: stepStatus(index, current),
        detail:
          isDownloading && attempt >= 2 ? t('setup.progress.attempt', { attempt }) : undefined,
        extra: isDownloading ? <SetupDownload label={label} download={download} /> : measured,
      };
    }),
  ];
  const isRefused = proxyHealth === 'authFailed';
  // A version that doesn't exist won't install on a retry; another one has to be chosen.
  const missingVersion =
    setup?.kind === 'failed' && setup.error.code === 'claude_version_unavailable'
      ? (setup.error.params?.version ?? '')
      : null;
  // A switch that failed leaves the version installed before; it is tried again.
  const switchVersion =
    setup?.kind === 'failed' && setup.error.code === 'claude_version_switch_failed'
      ? (setup.error.params?.version ?? '')
      : null;
  const versionToChoose = missingVersion ?? switchVersion;
  // Only the company can fix its own proxy's sign-in; there is no editor to offer.
  const isHidden = isProxyHidden(view);
  const note =
    missingVersion !== null
      ? t('setup.versionUnavailable', { version: missingVersion })
      : switchVersion !== null
        ? t('setup.switchFailed', { version: switchVersion })
        : left?.error
          ? t('setup.retrying')
          : isRefused
            ? t(isHidden ? 'managedProxy.setupAuthFailed' : 'setup.proxyAuthFailed')
            : proxyHealth === 'degraded'
              ? t('setup.proxyDegraded')
              : proxyHealth === 'down'
                ? t('setup.proxyDown')
                : null;
  const isDanger = isRefused || missingVersion !== null;

  return (
    <StartupPanel
      title={t('setup.title', { name: view.instance.name, program })}
      meta={t('setup.duration')}
      steps={steps}
      stepsLabel={t('setup.steps')}
    >
      {note && (
        <div className={styles.note} data-tone={isDanger ? 'danger' : 'warn'}>
          <span className={styles.noteText}>{note}</span>
          {versionToChoose !== null && (
            <Button
              size="small"
              onPress={() =>
                dialogs.open({
                  kind: 'accountSettings',
                  instanceId: view.instance.id,
                  section: 'general',
                  field: 'claudeVersion',
                })
              }
            >
              {t('errorAction.chooseClaudeVersion')}
            </Button>
          )}
          {isRefused && proxy && !isHidden && (
            <Button
              size="small"
              onPress={() => dialogs.open({ kind: 'proxyEditor', proxyId: proxy.id })}
            >
              {t('errorAction.editProxy')}
            </Button>
          )}
        </div>
      )}
      {onOpenShell && (
        <div className={styles.shell}>
          <Button size="small" icon={<SquareTerminal />} onPress={onOpenShell}>
            {t('setup.openShell')}
          </Button>
        </div>
      )}
    </StartupPanel>
  );
}
