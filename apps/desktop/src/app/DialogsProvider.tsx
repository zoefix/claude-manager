import { type ReactNode, useMemo, useRef, useState } from 'react';
import { AccountSettingsSheet } from '@/features/accounts/AccountSettingsSheet';
import { DeleteAccountDialog } from '@/features/accounts/DeleteAccountDialog';
import { OpenElsewhereDialog } from '@/features/accounts/desktop/OpenElsewhereDialog';
import { MoveDiskSheet } from '@/features/accounts/disk/MoveDiskSheet';
import { NewAccountSheet } from '@/features/accounts/NewAccountSheet';
import { BothSidesDialog } from '@/features/accounts/startChoice/BothSidesDialog';
import { StartChoiceSheet } from '@/features/accounts/startChoice/StartChoiceSheet';
import { CodexSignInSheet } from '@/features/codexAccount/CodexSignInSheet';
import { MoveDialog } from '@/features/continueInDesktop/MoveDialog';
import { EngineSignInSheet } from '@/features/engines/EngineSignInSheet';
import { HypervisorDialog } from '@/features/errors/HypervisorDialog';
import { ClaudeReportSheet } from '@/features/feedback/ClaudeReportSheet';
import { FeedbackSheet } from '@/features/feedback/FeedbackSheet';
import { ShareFolderSheet } from '@/features/folders/ShareFolderSheet';
import { ProxyEditorSheet } from '@/features/proxies/ProxyEditorSheet';
import { LogViewerSheet } from '@/features/settings/LogViewerSheet';
import { RestoreBackupSheet } from '@/features/settings/RestoreBackupSheet';
import { ImportSshSheet } from '@/features/sshServers/ImportSshSheet';
import { SshServerEditorSheet } from '@/features/sshServers/SshServerEditorSheet';
import { MoveToApplicationsDialog } from '@/features/updates/MoveToApplicationsDialog';
import { UpdateSheet } from '@/features/updates/UpdateSheet';
import { type DialogRequest, DialogsContext, type DialogsContextValue } from './dialogs';

/** Owns the one modal that can be open at a time and keeps it mounted while it closes. */
export function DialogsProvider({ children }: { children: ReactNode }) {
  const [request, setRequest] = useState<DialogRequest | null>(null);
  const [isOpen, setOpen] = useState(false);
  // Each opening starts afresh: a sheet opened again never shows what was typed last time.
  const [opening, setOpening] = useState(0);
  /** What the open one was asked for; null once it is put away. */
  const current = useRef<DialogRequest | null>(null);
  const value = useMemo<DialogsContextValue>(() => {
    /** One closed from outside, or for another in its place, cannot say itself that it ended. */
    const endCurrent = () => {
      const ended = current.current;
      current.current = null;
      if (ended?.kind === 'shareFolder') ended.onEnd?.(null);
    };
    return {
      open(next) {
        endCurrent();
        current.current = next;
        setRequest(next);
        setOpen(true);
        setOpening((count) => count + 1);
      },
      close() {
        endCurrent();
        setOpen(false);
      },
    };
  }, []);
  const onOpenChange = (open: boolean) => {
    // One that is gone and only now done with its work closes none that came after it.
    if (current.current !== request) return;
    if (!open) current.current = null;
    setOpen(open);
  };
  return (
    <DialogsContext.Provider value={value}>
      {children}
      {request && (
        <DialogHost key={opening} request={request} isOpen={isOpen} onOpenChange={onOpenChange} />
      )}
    </DialogsContext.Provider>
  );
}

function DialogHost({
  request,
  isOpen,
  onOpenChange,
}: {
  request: DialogRequest;
  isOpen: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const props = { isOpen, onOpenChange };
  switch (request.kind) {
    case 'newAccount':
      return <NewAccountSheet {...props} />;
    case 'accountSettings':
      return (
        <AccountSettingsSheet
          {...props}
          instanceId={request.instanceId}
          initialSection={request.section}
          initialField={request.field}
        />
      );
    case 'engineSignIn':
      return (
        <EngineSignInSheet
          {...props}
          instanceId={request.instanceId}
          engine={request.engine}
          isUnnamed={request.isUnnamed}
          onDone={request.onDone}
        />
      );
    case 'codexSignIn':
      return (
        <CodexSignInSheet {...props} instanceId={request.instanceId} onDone={request.onDone} />
      );
    case 'deleteAccount':
      return <DeleteAccountDialog {...props} instanceId={request.instanceId} />;
    case 'moveDisk':
      return <MoveDiskSheet {...props} instanceId={request.instanceId} trouble={request.trouble} />;
    case 'shareFolder':
      return (
        <ShareFolderSheet
          {...props}
          path={request.path}
          instanceIds={request.instanceIds}
          overlap={request.overlap}
          onEnd={request.onEnd}
        />
      );
    case 'proxyEditor':
      return (
        <ProxyEditorSheet {...props} proxyId={request.proxyId} isNotStored={request.isNotStored} />
      );
    case 'sshServerEditor':
      return <SshServerEditorSheet {...props} serverId={request.serverId} />;
    case 'sshImport':
      return <ImportSshSheet {...props} />;
    case 'restoreBackup':
      return <RestoreBackupSheet {...props} />;
    case 'logs':
      return <LogViewerSheet {...props} />;
    case 'feedback':
      return <FeedbackSheet {...props} />;
    case 'claudeReport':
      return <ClaudeReportSheet {...props} id={request.id} />;
    case 'update':
      return <UpdateSheet {...props} />;
    case 'moveToApplications':
      return <MoveToApplicationsDialog {...props} />;
    case 'hypervisor':
      return <HypervisorDialog {...props} initialStep={request.step} />;
    case 'startChoice':
      return <StartChoiceSheet {...props} instanceId={request.instanceId} />;
    case 'bothSides':
      return (
        <BothSidesDialog
          {...props}
          instanceId={request.instanceId}
          opening={request.opening}
          proceed={request.proceed}
        />
      );
    case 'openElsewhere':
      return <OpenElsewhereDialog {...props} instanceId={request.instanceId} app={request.app} />;
    case 'continueInDesktop':
      return <MoveDialog {...props} work={request.work} answer={request.answer} />;
  }
}
