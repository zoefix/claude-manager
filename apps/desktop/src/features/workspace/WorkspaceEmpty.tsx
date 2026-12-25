import { FolderOpen, Laptop, MessagesSquare } from 'lucide-react';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useUiPreferences } from '@/app/uiPreferences';
import { isCopyBlocked } from '@/features/accounts/copyRestriction';
import { AccountDesktopNotice } from '@/features/accounts/desktop/AccountDesktopStatus';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useChosenBoth, useStartChosen } from '@/features/accounts/startChoice/startMemory';
import { desktopInUse } from '@/features/accounts/startChoice/startSides';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { useCantStart } from '@/features/accounts/useAccountStatus';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { offersDesktopApp, providerName } from '@/features/claudeChat/provider';
import type { InstanceView } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { useFolded } from '@/lib/useFolded';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { DesktopInUseState } from './DesktopInUseState';
import { OneSideTip } from './OneSideTip';
import { useOfferedProviders } from './useOfferedProviders';
import { useOpenTab } from './useOpenTab';
import styles from './WorkspaceEmpty.module.css';

/**
 * What an account's terminal area shows before anything is open: a conversation on "This
 * computer", which needs no folder, or one in a project folder. An account with more than one
 * agent offers one with each, whom the person chose last ahead. An account that can't start (a
 * copy the company keeps stopped here, a disk that is missing, a sandbox being moved) offers
 * neither, since opening one would start it; the notice above says why. While the account is used
 * from 桌面版 it says so instead, unless the person chose to keep both; when 桌面版 failed to open,
 * it says why.
 */
export function WorkspaceEmpty({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const { id } = view.instance;
  const cantStart = useCantStart(view);
  const desktop = useAccountDesktop(id);
  const sides = useBothSides(view);
  const tabs = useOpenTab(view);
  const isBothChosen = useChosenBoth(id);
  const isStartChosen = useStartChosen(id);
  const { oneSideTipDismissed } = useUiPreferences();
  const others = useOfferedProviders(view, tabs.usual).filter((each) => each !== tabs.usual);
  if (!tabs.isReady) return null;
  const icon = others.length > 0 ? <MessagesSquare /> : <ProviderIcon provider={tabs.usual} />;
  const { kind } = view.status.state;
  const stopped = kind === 'stopped' || kind === 'failed';
  const project = tabs.current.kind === 'project' ? tabs.current.path : null;

  if (cantStart) {
    return (
      <EmptyState
        icon={icon}
        title={t('workspace.emptyTitle')}
        description={
          <span className={styles.line}>
            {isCopyBlocked(view.status) ? t('workspace.copyBlockedNote') : cantStart}
          </span>
        }
        actions={
          kind === 'moving' && (
            <Button onPress={() => dialogs.open({ kind: 'moveDisk', instanceId: id })}>
              {t('disks.move.showProgress')}
            </Button>
          )
        }
      />
    );
  }

  const hasSides = desktop.supported && offersDesktopApp(view.instance);
  const isDesktopShown = hasSides && desktopInUse(desktop.status) && !isBothChosen;
  // Said once, after the person first started the account on one side.
  const isTipShown =
    hasSides && !oneSideTipDismissed && isStartChosen && (isDesktopShown || kind === 'running');

  return (
    <>
      <AccountDesktopNotice
        view={view}
        status={desktop.status}
        onRetry={() => sides.beforeDesktop(desktop.open)}
      />
      {isDesktopShown ? (
        <DesktopInUseState view={view} />
      ) : (
        <EmptyState
          icon={icon}
          title={t('workspace.emptyTitle')}
          description={
            <WhereItStarts
              project={project === null ? null : { path: project, name: tabs.nameOf(project) }}
              startsAccount={stopped}
            />
          }
          actions={
            <>
              <Button
                variant="primary"
                icon={<ProviderIcon provider={tabs.usual} />}
                onPress={() => tabs.openDefault('claude')}
              >
                {t('codex.chat.newTab', { name: providerName(tabs.usual) })}
              </Button>
              {others.map((provider) => (
                <Button
                  key={provider}
                  icon={<ProviderIcon provider={provider} />}
                  onPress={() => tabs.openDefault('claude', provider)}
                >
                  {t('codex.chat.newTab', { name: providerName(provider) })}
                </Button>
              ))}
              <Button icon={<FolderOpen />} onPress={() => tabs.chooseFolder('claude')}>
                {t('workspace.chooseFolder')}
              </Button>
            </>
          }
        />
      )}
      {isTipShown && <OneSideTip />}
    </>
  );
}

/** The second takes a line of its own where the two do not fit on one, then the first wraps. */
const LINE_FOLDS = ['note', 'place'];

/** Where a conversation would open, and that a stopped account starts with it. */
function WhereItStarts({
  project,
  startsAccount,
}: {
  project: { path: string; name: string } | null;
  startsAccount: boolean;
}) {
  const { t } = useTranslation();
  const line = useRef<HTMLSpanElement>(null);
  const folded = useFolded(line, LINE_FOLDS);
  return (
    <span className={styles.start}>
      <span ref={line} className={styles.line} data-folded={folded || undefined}>
        {project === null ? (
          <span className={styles.folder} title={t('tabs.thisComputerHint')}>
            <Laptop aria-hidden="true" />
            {t('workspace.startsOnThisComputer')}
          </span>
        ) : (
          <span className={styles.folder} title={tildePath(project.path)}>
            <FolderOpen aria-hidden="true" />
            {t('workspace.startsInFolder', { folder: project.name })}
          </span>
        )}
        {startsAccount && <span className={styles.note}>{t('workspace.autoStart')}</span>}
      </span>
    </span>
  );
}
