import { createContext, useContext } from 'react';
import type {
  AccountSettingsField,
  AccountSettingsSection,
} from '@/features/accounts/accountSettingsSections';
import type { MoveTrouble } from '@/features/accounts/disk/moveEnds';
import type { MoveChoice } from '@/features/continueInDesktop/moveFlow';
import type { Work } from '@/features/continueInDesktop/work';
import type {
  ApiError,
  ClaudeEngine,
  DesktopApp,
  FolderView,
  InstanceId,
  ProxyId,
  SshServerId,
} from '@/ipc/types';

// Kept apart from the provider, which imports every sheet: editing a sheet during development
// must not recreate this context, or mounted consumers would lose their provider.

export interface EngineSignInRequest {
  instanceId: InstanceId;
  engine: ClaudeEngine;
  /** Somebody just signed in to Claude Desktop, and only the official page knows as whom. */
  isUnnamed?: boolean;
  onDone?: () => void;
}

export interface CodexSignInRequest {
  instanceId: InstanceId;
  onDone?: () => void;
}

/** The folder the person chose, and the shared one that now holds it. */
export interface SharedFolder {
  path: string;
  folder: FolderView;
}

/** Sheets and dialogs that can be opened from anywhere in the app. */
export type DialogRequest =
  | { kind: 'newAccount' }
  | {
      kind: 'accountSettings';
      instanceId: InstanceId;
      section?: AccountSettingsSection;
      /** The field to go to in that section. */
      field?: AccountSettingsField;
    }
  | { kind: 'deleteAccount'; instanceId: InstanceId }
  /**
   * Moving an account's sandbox to another disk: where to, or how the move under way goes.
   * `trouble` is what went wrong with the last one.
   */
  | { kind: 'moveDisk'; instanceId: InstanceId; trouble?: MoveTrouble }
  | {
      kind: 'shareFolder';
      path?: string;
      instanceIds?: InstanceId[];
      overlap?: ApiError;
      /** Hears what was shared, or null once it is away without, also for another dialog. */
      onEnd?: (shared: SharedFolder | null) => void;
    }
  | {
      kind: 'proxyEditor';
      proxyId?: ProxyId;
      /** Nothing is stored for it on this computer: opens at what has to be entered again. */
      isNotStored?: boolean;
    }
  | { kind: 'sshServerEditor'; serverId?: SshServerId }
  /** The hosts of `~/.ssh/config`, to register several at once. */
  | { kind: 'sshImport' }
  | { kind: 'restoreBackup' }
  | { kind: 'logs' }
  /** 「回饋問題或建議」: a bug report or a suggestion for the team. */
  | { kind: 'feedback' }
  /** Exactly what an account's Claude sent by itself with `cm-feedback`. */
  | { kind: 'claudeReport'; id: string }
  /** A newer version of the app: its notes, its download, installing it. */
  | { kind: 'update' }
  /** macOS: moving the app into the Applications folder, where it can update itself. */
  | { kind: 'moveToApplications' }
  /** Windows: turn on Windows Hypervisor Platform, or restart so it takes effect. */
  | { kind: 'hypervisor'; step: 'enable' | 'restart' }
  /** Signing Claude Code in to one of an account's engines (docs/engines.md). */
  | ({ kind: 'engineSignIn' } & EngineSignInRequest)
  /** Signing an account's Codex in, through OpenAI's page. */
  | ({ kind: 'codexSignIn' } & CodexSignInRequest)
  /** A stopped account the person starts: 桌面版 or 終端機版. */
  | { kind: 'startChoice'; instanceId: InstanceId }
  /**
   * The other side of an account is in use: says that both at once take more of its sandbox
   * before `proceed` opens this one.
   */
  | { kind: 'bothSides'; instanceId: InstanceId; opening: BothSidesOpening; proceed: () => void }
  /** An app of the account another Claude Manager shows: close it there and open it here. */
  | { kind: 'openElsewhere'; instanceId: InstanceId; app: DesktopApp }
  /** A conversation still at work is to go on in Claude Desktop: once that is done, or now. */
  | { kind: 'continueInDesktop'; work: Work; answer: (choice: MoveChoice | null) => void };

/**
 * What would make both sides run: a conversation or shell while 桌面版 is open, 「改用終端機版」
 * from the 桌面版 state, or 桌面版 while the account has conversations open here.
 */
export type BothSidesOpening = 'tab' | 'switch' | 'desktop';

export interface DialogsContextValue {
  open(request: DialogRequest): void;
  close(): void;
}

export const DialogsContext = createContext<DialogsContextValue | null>(null);

export function useDialogs(): DialogsContextValue {
  const context = useContext(DialogsContext);
  if (!context) throw new Error('useDialogs must be used inside <DialogsProvider>');
  return context;
}
