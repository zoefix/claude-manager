import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { baseName } from '@/lib/paths';
import type {
  AppLocation,
  BackupDestination,
  DropPosition,
  DroppedFile,
  EnableHypervisorResult,
  FileDropEvent,
  GateService,
  HostBridge,
  LinkedWindowInfo,
  MenuRequest,
  NoticePlace,
  QuitRequest,
  SystemSettingsPane,
  Unsubscribe,
  UpdateInstallStage,
  UpdateOutcome,
} from '../client';
import { DaemonError, toApiError } from '../errors';
import { toBytes } from './shell';
import { createWindowFrame } from './windowFrame';

const QUIT_EVENT = 'cm://quit';
const MENU_EVENT = 'cm://menu';
const UPDATE_INSTALL_EVENT = 'cm://update-install';
const NOTICE_OPEN_EVENT = 'cm://notice-open';
const MAX_DROPPED = 64;
const MAX_PATH_CHARS = 4096;

async function command<T>(
  name: string,
  args?: Record<string, unknown> | Uint8Array,
  options?: { headers: Record<string, string> },
): Promise<T> {
  try {
    return await invoke<T>(name, args, options);
  } catch (error) {
    throw new DaemonError(toApiError(error));
  }
}

/** Subscribes to a shell event; unsubscribing works even before listening has started. */
function on<T>(event: string, listener: (payload: T) => void): Unsubscribe {
  let isActive = true;
  const stop = listen<T>(event, ({ payload }) => {
    if (isActive) listener(payload);
  });
  return () => {
    isActive = false;
    void stop.then((unlisten) => unlisten());
  };
}

/** A quit request as the shell sends it. */
interface NumberedQuitRequest extends QuitRequest {
  number: number;
}

/**
 * Says that a quit request arrived before anything decides about it: the shell takes a page that
 * says nothing within seconds for stuck, and quits without it.
 */
function onQuitRequested(listener: (request: QuitRequest) => void): Unsubscribe {
  return on<NumberedQuitRequest>(QUIT_EVENT, ({ number, stopAll }) => {
    void command('app_quit_heard', { number }).catch(() => {});
    listener({ stopAll });
  });
}

function droppedFiles(paths: unknown): DroppedFile[] {
  if (!Array.isArray(paths)) return [];
  return paths
    .slice(0, MAX_DROPPED)
    .filter(
      (path): path is string =>
        typeof path === 'string' && path !== '' && path.length <= MAX_PATH_CHARS,
    )
    .map((path) => ({ path, file: null, name: baseName(path) }));
}

/** The web view reports physical pixels; the page lays out in CSS pixels. */
function cssPosition(position: unknown): DropPosition | undefined {
  const { x, y } = (position ?? {}) as { x?: unknown; y?: unknown };
  if (typeof x !== 'number' || typeof y !== 'number') return undefined;
  if (!Number.isFinite(x) || !Number.isFinite(y)) return undefined;
  const scale = window.devicePixelRatio || 1;
  return { x: x / scale, y: y / scale };
}

/**
 * Drags from this computer, as the web view's drag and drop events report them
 * (`dragDropEnabled`): paths only, never the files themselves.
 */
function onFileDrop(listener: (event: FileDropEvent) => void): Unsubscribe {
  let isActive = true;
  const stop = getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (!isActive) return;
    if (payload.type === 'leave') {
      listener({ phase: 'leave' });
      return;
    }
    const position = cssPosition(payload.position);
    if (payload.type === 'enter') listener({ phase: 'enter', position });
    else if (payload.type === 'over') {
      if (position) listener({ phase: 'over', position });
    } else if (payload.type === 'drop') {
      listener({ phase: 'drop', files: droppedFiles(payload.paths), position });
    }
  });
  return () => {
    isActive = false;
    void stop.then(
      (unlisten) => unlisten(),
      () => {},
    );
  };
}

/** The native side of the desktop shell (src-tauri/src/commands/host.rs and app.rs). */
export function createTauriHost(): HostBridge {
  let hasPainted = false;
  return {
    appVersion: __APP_VERSION__,
    ready() {
      if (hasPainted) return;
      hasPainted = true;
      void command('app_ready').catch(() => {});
    },
    pickFolder: () => command<string | null>('folder_pick'),
    pickBackupFile: () => command<string | null>('backup_pick'),
    chooseBackupDestination: (suggestedName) =>
      command<BackupDestination | null>('backup_destination', { suggestedName }),
    pickAccountArchive: () => command<string | null>('account_archive_pick'),
    pickSshKey: () => command<string | null>('ssh_key_pick'),
    pickAvatarImage: () => command<string | null>('avatar_pick'),
    chooseAccountArchiveDestination: (suggestedName) =>
      command<BackupDestination | null>('account_archive_destination', { suggestedName }),
    readDroppedImage: async (path, purpose) =>
      new Blob([
        toBytes(
          await command<ArrayBuffer | number[]>(
            'dropped_image_read',
            purpose ? { path, purpose } : { path },
          ),
        ),
      ]),
    readDroppedFile: async (path) =>
      new Blob([toBytes(await command<ArrayBuffer | number[]>('dropped_file_read', { path }))]),
    readSharedImage: async (instance, path) =>
      new Blob([
        toBytes(await command<ArrayBuffer | number[]>('shared_image_read', { instance, path })),
      ]),
    copyImage: (png) => command('image_copy', png),
    saveImage: (suggestedName, data) =>
      command<string | null>('image_save', data, { headers: { 'x-file-name': suggestedName } }),
    revealInFinder: (path, within) =>
      command('reveal_path', { path, ...(within ? { within } : {}) }),
    openSystemSettings: (pane: SystemSettingsPane) => command('open_system_settings', { pane }),
    enableHypervisorPlatform: () => command<EnableHypervisorResult>('enable_hypervisor_platform'),
    restartWindows: () => command('restart_windows'),
    openExternal: (url) => command('open_external', { url }),
    openInEditor: (instance, path, line, within) =>
      command('open_in_editor', {
        instance,
        path,
        ...(line === undefined ? {} : { line }),
        ...(within ? { within } : {}),
      }),
    copyText: (text) => command('clipboard_write', { text }),
    getLaunchAtLogin: () => command<boolean>('autostart_get'),
    setLaunchAtLogin: (enabled) => command('autostart_set', { enabled }),
    isVoiceOverRunning: () => command<boolean>('voice_over_running'),
    showWindow: () => command('window_show'),
    setBadgeCount: (count) => command('attention_badge', { count }),
    requestAttention: () => command('attention_request'),
    setCanReopen: (canReopen) => command('menu_can_reopen', { canReopen }),
    setNewTab: (provider) => command('menu_new_tab', { provider }),
    takeNoticePlace: () => command<NoticePlace | null>('notice_open_take'),
    onNoticeOpen: (listener) => on<unknown>(NOTICE_OPEN_EVENT, () => listener()),
    quit: ({ stopAll }) => command('app_quit', { stopAll }),
    installUpdate: () => command('update_install'),
    onUpdateInstallStage: (listener) =>
      on<{ stage: UpdateInstallStage }>(UPDATE_INSTALL_EVENT, ({ stage }) => listener(stage)),
    updateOutcome: () => command<UpdateOutcome | null>('update_outcome'),
    appLocation: () => command<AppLocation | null>('app_location'),
    launchBlocked: () => command<AppLocation | null>('app_launch_blocked'),
    launchBlockedService: () => command<GateService>('app_launch_blocked_service'),
    moveToApplications: () => command('app_move_to_applications'),
    restartBackgroundService: () => command('daemon_restart'),
    revealLogs: () => command('logs_reveal'),
    openLicenses: () => command('licenses_open'),
    collectDiagnostics: () => command<string>('diagnostics_collect'),
    onQuitRequested,
    onMenuAction: (listener) => on<MenuRequest>(MENU_EVENT, listener),
    onFileDrop,
    windowFrame: createWindowFrame(),
    linkedWindow: () => command<LinkedWindowInfo | null>('linked_window_info'),
    endLinkedWindow: () => command('linked_window_end'),
  };
}
