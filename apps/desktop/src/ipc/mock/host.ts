import { isWindows } from '@/lib/platform';
import type {
  AppLocation,
  DroppedFile,
  GateService,
  HostBridge,
  LinkedWindowInfo,
  NoticePlace,
  QuitRequest,
  UpdateInstallStage,
  UpdateOutcome,
  WindowFrameHost,
} from '../client';
import { apiError } from '../errors';
import { createMockFileDrop } from './fileDrop';
import { HOME, PICKABLE_FOLDERS } from './fixtures';

const LAUNCH_AT_LOGIN_KEY = 'cm-mock:launch-at-login';
/** A PNG of one pixel, standing for the pictures the developer page drops. */
const DROPPED_PICTURE =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
/** About what the shell takes to stop a stuck background service and hear the new one answer. */
const RESTART_MILLISECONDS = 1800;

function wait(milliseconds: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, milliseconds));
}

/**
 * Stands in for the Tauri shell in a browser: dialogs return canned answers, ⌘Q (⌥⌘Q to stop
 * everything) is routed to the app instead of the browser where possible, and files dropped on
 * the window are handed over without a path, as a browser gives them.
 */
export interface MockHost extends HostBridge {
  /** What the app menu's Quit item will do in the shell. */
  simulateQuitRequest(request?: QuitRequest): void;
  /** The person opened a card of the notice window, or chose its settings there. */
  simulateNoticeOpen(place: NoticePlace): void;
  /** Files dragged onto the window from this computer; the next message box takes them. */
  simulateFileDrop(files: readonly DroppedFile[]): void;
  /** A step of installing an update, as the Windows shell reports it. */
  simulateInstallStage(stage: UpdateInstallStage): void;
  /** What the next launch says about the last update. */
  simulateUpdateOutcome(outcome: UpdateOutcome | null): void;
  /**
   * What restarting the background service does from now on. The scenarios set it, so a restart
   * can free a service that stopped answering, or fail.
   */
  handleServiceRestart(restart: () => Promise<void>): void;
}

/** What the shell gathers on its own, already masked: the home folder as ~, no email. */
function sampleDiagnostics(): string {
  const at = (secondsAgo: number) => new Date(Date.now() - secondsAgo * 1000).toISOString();
  return [
    `Claude Manager ${__APP_VERSION__} (dev)`,
    'macOS 26.1 (25B78) · arm64 · zh-TW',
    'Data: ~/Library/Application Support/dev.zoe.claude-manager',
    'Logs: ~/Library/Logs/dev.zoe.claude-manager',
    'Background service: pid 4242 · cm-daemon 0.1.29 · started 3 h 12 min ago · not answering',
    '',
    '== gui.log (last 5 lines) ==',
    `${at(42)} INFO cm_desktop::connect: connecting socket=~/Library/Application Support/dev.zoe.claude-manager/run/cm.sock`,
    `${at(37)} WARN cm_desktop::connect: no answer after the socket accepted elapsed_ms=5004`,
    `${at(31)} INFO cm_desktop::connect: reconnecting attempt=2 delay_ms=400`,
    `${at(26)} WARN cm_desktop::connect: no answer after the socket accepted elapsed_ms=5001`,
    `${at(3)} INFO cm_desktop::diagnostics: collected for the person`,
    '',
    '== daemon-2026-11-17.log (last 4 lines) ==',
    `${at(11_540)} INFO cm_daemon::server: listening path=run/cm.sock`,
    `${at(11_538)} INFO cm_daemon::server: client connected client=gui version=0.1.29`,
    `${at(10_902)} INFO cm_daemon::instance: stopped account=claude4 reason=idle`,
    `${at(4_210)} WARN cm_daemon::server: request handler busy method=auth.status waited_ms=30000`,
  ].join('\n');
}

/** A browser tab can't be minimized or maximized; the buttons only change their look. */
function createMockWindowFrame(): WindowFrameHost {
  let isMaximized = false;
  const listeners = new Set<(isMaximized: boolean) => void>();
  return {
    async minimize() {},
    async toggleMaximize() {
      isMaximized = !isMaximized;
      for (const listener of listeners) listener(isMaximized);
    },
    async close() {
      console.warn('The window would close now (mock).');
    },
    onMaximizedChange(listener) {
      listeners.add(listener);
      listener(isMaximized);
      return () => listeners.delete(listener);
    },
  };
}

export interface MockHostOptions {
  /** What the shell does before quitting with `stopAll`. */
  stopAll(): Promise<void>;
  /** What the shell does to install a downloaded update. */
  installUpdate(): Promise<void>;
  /** Whether time passes as in the app, for the steps of installing. */
  live: boolean;
  /** Where the shell finds the app on disk. */
  appLocation(): AppLocation | null;
  /** What the shell does to move the app into the Applications folder. */
  moveToApplications(): Promise<void>;
  /** Where the launch was refused to start from, if it was. */
  launchBlocked?(): AppLocation | null;
  /** The background service the shell finds while the launch is blocked. */
  launchBlockedService?(): Promise<GateService>;
  /** What the window is when it shows another computer. */
  linkedWindow?(): LinkedWindowInfo | null;
  /** The folder a scene has the person pick; null for the usual ones in turn. */
  pickedFolder?(): string | null;
}

export function createMockHost({
  stopAll,
  installUpdate,
  live,
  appLocation,
  moveToApplications,
  launchBlocked,
  launchBlockedService,
  linkedWindow,
  pickedFolder,
}: MockHostOptions): MockHost {
  let nextFolder = 0;
  let restartService = () => wait(RESTART_MILLISECONDS);
  let outcome: UpdateOutcome | null = null;
  const stageListeners = new Set<(stage: UpdateInstallStage) => void>();
  const reportStage = (stage: UpdateInstallStage) => {
    for (const listener of stageListeners) listener(stage);
  };
  const fileDrop = createMockFileDrop();
  let noticePlace: NoticePlace | null = null;
  const noticeListeners = new Set<() => void>();
  const quitListeners = new Set<(request: QuitRequest) => void>();
  const requestQuit = (request: QuitRequest = { stopAll: false }) => {
    for (const listener of quitListeners) listener(request);
  };

  if (typeof window !== 'undefined') {
    window.addEventListener(
      'keydown',
      (event) => {
        if (event.metaKey && event.code === 'KeyQ') {
          event.preventDefault();
          requestQuit({ stopAll: event.altKey });
        }
      },
      { capture: true },
    );
  }

  return {
    appVersion: __APP_VERSION__,
    ready() {},
    async pickFolder() {
      await wait(250);
      const staged = pickedFolder?.();
      if (staged) return staged;
      const folder = PICKABLE_FOLDERS[nextFolder % PICKABLE_FOLDERS.length] ?? null;
      nextFolder += 1;
      return folder;
    },
    async pickBackupFile() {
      await wait(250);
      return '/Users/me/Documents/Claude Manager 2026-10-01.cmbackup';
    },
    async pickSshKey() {
      await wait(250);
      return '/Users/me/.ssh/id_ed25519';
    },
    async pickAvatarImage() {
      await wait(250);
      return '/Users/me/Pictures/avatar.png';
    },
    async pickAccountArchive() {
      return '/Users/me/Documents/Claude Manager account.cmaccount';
    },
    async chooseAccountArchiveDestination(suggestedName) {
      return { path: `/Users/me/Documents/${suggestedName}`, replaces: false };
    },
    async chooseBackupDestination(suggestedName) {
      await wait(250);
      return { path: `/Users/me/Documents/${suggestedName}`, replaces: false };
    },
    async revealInFinder() {},
    async openSystemSettings() {},
    async enableHypervisorPlatform() {
      await wait(600);
      return { outcome: 'restart_required' };
    },
    async restartWindows() {},
    async readDroppedImage() {
      // A browser hands over the dropped files themselves, never a path to read.
      throw apiError('not_found', 'no file was dropped at that path');
    },
    async readDroppedFile(path) {
      // Only the developer page's drops come with paths (`scenarios.dropFiles`): what they name
      // in the demo's home folder has a stand-in.
      if (!path.startsWith(`${HOME}/`)) {
        throw apiError('not_found', 'no file was dropped at that path');
      }
      if (!path.endsWith('.png')) return new Blob([`A stand-in for ${path}\n`]);
      return new Blob([Uint8Array.from(atob(DROPPED_PICTURE), (byte) => byte.charCodeAt(0))]);
    },
    async readSharedImage(_instance, path) {
      if (!path.startsWith(`${HOME}/Developer/`)) {
        throw apiError(
          'folder_not_shared',
          'the picture is not in a folder shared with the account',
        );
      }
      return new Blob([Uint8Array.from(atob(DROPPED_PICTURE), (byte) => byte.charCodeAt(0))]);
    },
    // Nothing of this browser's own clipboard is touched.
    async copyImage() {},
    async saveImage(suggestedName, data) {
      const blob = new Blob([data.slice()]);
      const link = document.createElement('a');
      link.href = URL.createObjectURL(blob);
      link.download = suggestedName;
      link.click();
      URL.revokeObjectURL(link.href);
      return `~/Downloads/${suggestedName}`;
    },
    async openExternal(url) {
      if (/^https?:\/\//i.test(url)) window.open(url, '_blank', 'noopener,noreferrer');
    },
    async openInEditor(_instance, path) {
      // Nothing is on disk here: a path in the demo's shared folders "opens", others are refused.
      if (!path.startsWith(`${HOME}/Developer/`)) {
        throw apiError('folder_not_shared', 'the file is not in a folder shared with the account');
      }
      if (path.endsWith('/missing.md')) throw apiError('not_found', 'no such file');
    },
    async copyText(text) {
      try {
        await navigator.clipboard.writeText(text);
      } catch {
        // Clipboard access can be refused outside a user gesture; nothing else to do.
      }
    },
    async getLaunchAtLogin() {
      try {
        return localStorage.getItem(LAUNCH_AT_LOGIN_KEY) === 'true';
      } catch {
        return false;
      }
    },
    async setLaunchAtLogin(enabled) {
      try {
        localStorage.setItem(LAUNCH_AT_LOGIN_KEY, String(enabled));
      } catch {
        // Storage may be unavailable in private windows; the toggle simply won't persist.
      }
    },
    async isVoiceOverRunning() {
      return false;
    },
    async showWindow() {},
    async setBadgeCount() {},
    async requestAttention() {},
    async setCanReopen() {},
    async setNewTab() {},
    async takeNoticePlace() {
      const taken = noticePlace;
      noticePlace = null;
      return taken;
    },
    onNoticeOpen(listener) {
      noticeListeners.add(listener);
      return () => noticeListeners.delete(listener);
    },
    async installUpdate() {
      // The Windows shell asks for administrator rights before anything stops.
      if (isWindows()) {
        for (const stage of ['preparing', 'elevating', 'stopping'] as const) {
          reportStage(stage);
          await wait(live ? 900 : 0);
        }
      }
      await installUpdate();
    },
    onUpdateInstallStage(listener) {
      stageListeners.add(listener);
      return () => stageListeners.delete(listener);
    },
    async updateOutcome() {
      const told = outcome;
      outcome = null;
      return told;
    },
    appLocation: async () => appLocation(),
    launchBlocked: async () => launchBlocked?.() ?? null,
    launchBlockedService: async () => (await launchBlockedService?.()) ?? { state: 'none' },
    moveToApplications: () => moveToApplications(),
    restartBackgroundService: () => restartService(),
    async revealLogs() {},
    async openLicenses() {},
    async collectDiagnostics() {
      await wait(300);
      return sampleDiagnostics();
    },
    async quit(request) {
      if (request.stopAll) await stopAll();
      console.warn('Claude Manager would quit now (mock).');
    },
    onQuitRequested(listener) {
      quitListeners.add(listener);
      return () => quitListeners.delete(listener);
    },
    onMenuAction() {
      // A browser has no native menu bar.
      return () => {};
    },
    onFileDrop: (listener) => fileDrop.onFileDrop(listener),
    windowFrame: createMockWindowFrame(),
    linkedWindow: async () => linkedWindow?.() ?? null,
    async endLinkedWindow() {
      console.warn('The linked window would close now (mock).');
    },
    simulateQuitRequest: requestQuit,
    simulateNoticeOpen(place) {
      noticePlace = place;
      for (const listener of noticeListeners) listener();
    },
    simulateFileDrop: (files) => fileDrop.simulateFileDrop(files),
    simulateInstallStage: reportStage,
    simulateUpdateOutcome(next) {
      outcome = next;
    },
    handleServiceRestart(restart) {
      restartService = restart;
    },
  };
}
