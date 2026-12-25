import { useNavigate, useParams } from '@tanstack/react-router';
import { UserRoundX } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { DiskMissingNotice } from '@/features/accounts/disk/DiskMissingNotice';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { ChatFindBar } from '@/features/claudeChat/find/ChatFindBar';
import { FindBar } from '@/features/terminal/FindBar';
import { useShownChat } from '@/features/terminal/shownChat';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot, useInstances } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { CopyBlockedNotice } from './CopyBlockedNotice';
import { NetworkCutBanner } from './NetworkCutBanner';
import { RestartNotice } from './RestartNotice';
import { useNewTabInMenuBar } from './useNewTabInMenuBar';
import { useOpenTab } from './useOpenTab';
import { useWorkspaceShortcuts } from './useWorkspaceShortcuts';
import styles from './WorkspacePage.module.css';
import { WorkspaceToolbar } from './WorkspaceToolbar';

export function WorkspacePage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const params = useParams({ strict: false });
  const slot = Number(params.slot);
  const { data: instances } = useInstances();
  const view = useInstanceBySlot(slot);

  if (!view) {
    if (!instances) return null;
    return (
      <div className={styles.missing}>
        <div className={styles.dragStrip} data-tauri-drag-region>
          <h1 className="visually-hidden" tabIndex={-1} data-page-title>
            {t('workspace.notFoundTitle')}
          </h1>
        </div>
        <EmptyState
          icon={<UserRoundX />}
          title={t('workspace.notFoundTitle')}
          description={t('workspace.notFoundDescription')}
          actions={
            <Button variant="primary" onPress={() => void navigate({ to: '/accounts' })}>
              {t('workspace.backToOverview')}
            </Button>
          }
        />
      </div>
    );
  }
  return <Workspace key={view.instance.id} view={view} />;
}

type FindKind = 'chat' | 'terminal';

/** Which find ⌘F opens on a tab: the chat's while its conversation is on screen, over or not. */
export function useFindKind(tabId: string | null): FindKind {
  const tab = useTerminalStore((state) => (tabId ? (state.tabs[tabId] ?? null) : null));
  return useShownChat(tab).isShown ? 'chat' : 'terminal';
}

/**
 * The find bar of the tab on screen. The chat's closes when the tab or the pane changes; the
 * terminal's follows the active tab, as it always has.
 */
export function WorkspaceFindBar({
  slot,
  isOpen,
  onClose,
}: {
  slot: number;
  isOpen: boolean;
  onClose: () => void;
}) {
  const active = useTerminalStore((state) => state.active[slot] ?? null);
  const kind = useFindKind(active);
  const [opened, setOpened] = useState<{ kind: FindKind; tabId: string } | null>(null);
  if (isOpen && active && !opened) setOpened({ kind, tabId: active });
  if (!isOpen && opened) setOpened(null);
  const isGone =
    opened !== null &&
    (opened.kind !== kind || (opened.kind === 'chat' && opened.tabId !== active));
  useEffect(() => {
    if (isGone) onClose();
  }, [isGone, onClose]);
  if (!isOpen || !active || !opened || isGone) return null;
  return opened.kind === 'chat' ? (
    <ChatFindBar key={opened.tabId} tabId={opened.tabId} onClose={onClose} />
  ) : (
    <FindBar key={active} tabId={active} onClose={onClose} />
  );
}

function Workspace({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  const { slot } = view.instance;
  const [findOpen, setFindOpen] = useState(false);

  useWorkspaceShortcuts({ view, actions, tabs, openFind: () => setFindOpen(true) });
  useNewTabInMenuBar(tabs.usual);

  const { pendingRestart, state } = view.status;
  return (
    <div className={styles.workspace}>
      <WorkspaceToolbar view={view} actions={actions} tabs={tabs} />
      <NetworkCutBanner view={view} />
      <CopyBlockedNotice view={view} />
      <DiskMissingNotice view={view} shape="strip" />
      {pendingRestart && state.kind === 'running' && <RestartNotice onRestart={actions.restart} />}
      <div className={styles.body}>
        <TerminalArea
          view={view}
          findBar={
            <WorkspaceFindBar slot={slot} isOpen={findOpen} onClose={() => setFindOpen(false)} />
          }
        />
      </div>
    </div>
  );
}
