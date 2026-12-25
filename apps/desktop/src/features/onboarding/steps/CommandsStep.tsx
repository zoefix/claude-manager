import { useQueryClient } from '@tanstack/react-query';
import { CircleCheck, SquareTerminal, TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commandsOf } from '@/features/accounts/accountCommands';
import { programName } from '@/features/claudeChat/provider';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstances, useShortcuts } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { CommandStatus } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { pathTarget } from '@/lib/pathTarget';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { InlineError } from '@/ui/InlineError';
import { StepLayout } from '../StepLayout';
import type { useOnboardingFlow } from '../useOnboardingFlow';
import styles from './steps.module.css';

function conflictOf(command: CommandStatus): string | null {
  if (command.link === 'conflict') return command.name;
  const resolution = command.resolution;
  if (!resolution) return null;
  switch (resolution.kind) {
    case 'alias':
      return `alias ${command.name}='${resolution.definition}'`;
    case 'program':
      return resolution.path;
    case 'function':
      return resolution.file ?? command.name;
    case 'builtin':
    case 'keyword':
      return command.name;
    default:
      return null;
  }
}

/** Shows exactly what gets installed and where, and changes PATH only on request. */
export function CommandsStep({ flow }: { flow: ReturnType<typeof useOnboardingFlow> }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const { data: status } = useShortcuts();
  const { data: instances } = useInstances();
  const install = useDaemonMutation('shortcuts.install', {
    onSuccess: (next) => queryClient.setQueryData(queryKeys.shortcuts, next),
  });
  // One request at a time; only the button that started it shows progress.
  const addingToPath = install.isPending && install.variables?.addToPath === true;
  const installing = install.isPending && !addingToPath;
  const back = (
    <Button variant="plain" onPress={flow.back}>
      {t('onboarding.back')}
    </Button>
  );

  if (!status) {
    return (
      <StepLayout
        icon={<SquareTerminal />}
        title={t('onboarding.commands.title')}
        subtitle={t(
          isWindows() ? 'settings.commands.windows.checking' : 'settings.commands.checking',
        )}
        secondary={back}
        primary={
          <Button variant="primary" isDisabled>
            {t('onboarding.commands.install')}
          </Button>
        }
      >
        <ul className={styles.rows} aria-hidden="true">
          {Array.from({ length: (instances?.length ?? 3) + 1 }, (_, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: placeholder rows never move.
            <li key={index} className={styles.commandRow}>
              <span className={styles.placeholder} data-size="chip" />
              <span className={styles.placeholder} style={{ width: `${44 + (index % 3) * 8}%` }} />
            </li>
          ))}
        </ul>
      </StepLayout>
    );
  }

  const dir = tildePath(status.dir);
  const target = pathTarget(status.rcFile, t);
  /** What an account's command opens, once the account is known. */
  const opened = (command: CommandStatus) => {
    const view = instances?.find(({ instance }) => instance.id === command.instance);
    const agent = view && commandsOf(view).find((each) => each.command === command.name);
    return agent && { name: view.instance.name, program: programName(agent.provider) };
  };
  const location = t('onboarding.commands.location', { dir });

  return (
    <StepLayout
      icon={<SquareTerminal />}
      title={t('onboarding.commands.title')}
      subtitle={status.dirOnPath ? `${location} · ${t('onboarding.commands.onPath')}` : location}
      secondary={back}
      primary={
        status.installed ? (
          <Button variant="primary" onPress={flow.next}>
            {t('onboarding.continue')}
          </Button>
        ) : (
          <Button
            variant="primary"
            isPending={installing}
            isDisabled={addingToPath}
            onPress={() => install.mutate({ addToPath: false })}
          >
            {t('onboarding.commands.install')}
          </Button>
        )
      }
    >
      <ul className={styles.rows}>
        {status.commands.map((command) => {
          const conflict = conflictOf(command);
          const opens = opened(command);
          return (
            <li key={command.name} className={styles.commandRow}>
              <Chip variant="command" className={styles.commandName}>
                {command.name}
              </Chip>
              <span className={styles.commandText}>
                {command.instance === null
                  ? t('onboarding.commands.managerCommand')
                  : opens && t('onboarding.commands.accountCommand', opens)}
              </span>
              {command.link === 'installed' && !conflict && (
                <span
                  className={styles.ok}
                  role="img"
                  aria-label={t('onboarding.commands.installed')}
                >
                  <CircleCheck aria-hidden="true" />
                </span>
              )}
              {conflict && (
                <span className={styles.conflict}>
                  <TriangleAlert aria-hidden="true" />
                  <span>{t('onboarding.commands.conflict', { what: conflict })}</span>
                </span>
              )}
            </li>
          );
        })}
      </ul>
      {status.dirOnPath === false && (
        <InlineError
          tone="warn"
          title={t('onboarding.commands.notOnPath', { dir })}
          hint={t(
            target.userVariable
              ? 'onboarding.commands.windows.notOnPathDescription'
              : 'onboarding.commands.notOnPathDescription',
            { file: target.name },
          )}
          actions={
            <Button
              size="small"
              isPending={addingToPath}
              isDisabled={installing}
              onPress={() => install.mutate({ addToPath: true })}
            >
              {t('onboarding.commands.addToPath')}
            </Button>
          }
        />
      )}
      {install.error && <ErrorNotice error={toApiError(install.error)} />}
    </StepLayout>
  );
}
