import type { MethodName, ParamsOf, ResultOf } from './methods';
import type {
  ApiError,
  Appearance,
  AttachChatHost,
  AttachParams,
  ChatAppRequest,
  ChatDesktop,
  ChatEventBatch,
  ChatHostSlot,
  ChatOpened,
  ChatRef,
  DaemonEvent,
  DeskNoticePlace,
  LanguagePreference,
  OpenSshTerminal,
  PluginImage,
  Provider,
  StreamEvent,
  TailLogs,
  WatchChatParams,
} from './types';

export type Unsubscribe = () => void;

/**
 * How the app is connected to the background service. `incompatible`: the background service
 * is another version and replacing it has not worked yet; the app keeps trying.
 * `waitingForKeychain`: it doesn't answer because macOS is asking the person whether it may read
 * the keychain; it connects by itself once they allow it.
 */
export type ConnectionState =
  | 'connecting'
  | 'connected'
  | 'reconnecting'
  | 'incompatible'
  | 'waitingForKeychain';

export interface TerminalHandlers {
  /**
   * Control messages: boot progress, ready, notices, exit, error. A held session's stream also
   * brings `replay`, `resize`, `live` and its last message `detached` (docs/protocol.md).
   */
  onEvent(event: StreamEvent): void;
  /** Terminal output. Call `ack` once the bytes are rendered. */
  onData(data: Uint8Array): void;
}

export interface TerminalSession {
  write(data: string | Uint8Array): void;
  /** Pastes an image into this ready Claude session without submitting input. */
  pasteImage(png: Uint8Array, isCurrent?: () => boolean): Promise<void>;
  /** Reads an image only for an explicit paste gesture in this session. */
  captureClipboardImage(): Promise<Uint8Array | null>;
  resize(cols: number, rows: number): void;
  /** Reports rendered output so the host can keep reading (flow control). */
  ack(bytes: number): void;
  /** Ends the session. */
  close(): void;
}

/**
 * A session the background service holds for a chat host: reloading the page or quitting the
 * app leaves its program running. `close` still ends it.
 */
export interface HeldTerminalSession extends TerminalSession {
  /** Lets go on purpose; the program goes on and `attachChatHost` finds it again. */
  detach(): void;
  /**
   * Takes the terminal's size back from a phone that has it (`ChatHost.terminalFit`): the size
   * of the last `resize` comes before any input sent after this. Nothing changes while the
   * window has it.
   */
  takeSize(): void;
}

export interface LogTail {
  close(): void;
}

/** `/clear`: the same `claude` goes on as the conversation `chat`; its `opened` comes next. */
export interface ChatFollowed {
  previous: ChatRef;
  chat: ChatRef;
}

/**
 * What one viewer of a conversation the daemon runs hears, in the daemon's order. Each handler
 * runs to its end before the next message; the stream holds reading back while the window is
 * behind and catches up by itself (a new `onOpened`), so a viewer never sees a lag.
 */
export interface ChatWatchHandlers {
  /**
   * First, before anything else: the daemon's id for this viewer, the same for this window
   * place every time. `chat.command` names it as `viewer`; a card answered with it is this
   * viewer's own answer.
   */
  onWatching?(viewer: string): void;
  /**
   * The snapshot, or the events after `after`; again after catching up and after
   * `onFollowed`. A snapshot replaces what the viewer shows.
   */
  onOpened(opened: ChatOpened): void;
  onEvents(batch: ChatEventBatch): void;
  /** What only the desktop shows, whole, when it changed. */
  onDesktop?(desktop: ChatDesktop): void;
  /** Something Claude asks the app; the ones not answered yet come again on every watch. */
  onAppRequest?(request: ChatAppRequest): void;
  onFollowed?(followed: ChatFollowed): void;
  /**
   * The watch ended without `close()`, once, and nothing follows. `error.code` says why:
   * `disconnected` (the background service went away: watch again once connected), `busy`
   * (it kept falling behind), `not_found`, `instance_not_running`, `invalid_request` with
   * `params.reason` `unsupported` (this background service runs no conversations: use the
   * stage 1 tab), or `internal`. A reloading page ends its watches without telling it.
   */
  onEnd(error: ApiError): void;
}

/** One place of the window watching one conversation: one viewer, for as long as it lasts. */
export interface ChatWatch {
  /** The daemon's id for this viewer, once `onWatching` said it; null before. */
  viewer(): string | null;
  /** Stops watching; the daemon lets the viewer go. No handler runs afterwards. */
  close(): void;
}

/**
 * The seam between the interface and the background service. Components reach it only
 * through `useDaemon()`; a mock implements it in the browser and in tests, and the Tauri
 * shell implements it with `invoke` and Channels.
 */
export interface DaemonClient {
  call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>>;
  /** Events start with a `snapshot`, and again after every reconnect. */
  subscribe(listener: (event: DaemonEvent) => void): Unsubscribe;
  onConnectionChange(listener: (state: ConnectionState) => void): Unsubscribe;
  connectionState(): ConnectionState;
  attachTerminal(params: AttachParams, handlers: TerminalHandlers): TerminalSession;
  /** A login shell on a registered SSH server; images can't be pasted into it. */
  attachSshTerminal(params: OpenSshTerminal, handlers: TerminalHandlers): TerminalSession;
  /**
   * Starts a chat tab's session as `host`'s role (`terminal.attach` with `host`), held by the
   * background service.
   */
  startHeldTerminal(
    params: AttachParams,
    host: ChatHostSlot,
    handlers: TerminalHandlers,
  ): HeldTerminalSession;
  /**
   * Watches a held session again (`chatHost.attach`): `replay`, the kept output with its
   * `resize`s, `live`, then live output.
   */
  attachChatHost(params: AttachChatHost, handlers: TerminalHandlers): HeldTerminalSession;
  /**
   * Watches a conversation the daemon runs (`chat.watch`) from one place of this window; the
   * shell names the window. Requests go through `call` (see `chatCalls`).
   */
  watchChat(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch;
  /** Log text arrives in chunks of whole lines. */
  tailLogs(params: TailLogs, onLine: (line: string) => void): LogTail;
}

export type SystemSettingsPane =
  | 'filesAndFolders'
  | 'storage'
  | 'screenRecording'
  | 'accessibility';

/** How turning on Windows Hypervisor Platform ended. */
export type EnableHypervisorResult =
  | { outcome: 'enabled' }
  | { outcome: 'restart_required' }
  | { outcome: 'cancelled' }
  | { outcome: 'failed'; exitCode: number };

/**
 * Windows: where installing an update stands before the app quits. `elevating` is while Windows
 * asks for administrator rights; `applying` while a patch's setup program writes and checks the
 * new files; `downloadingWhole` while the whole update downloads because the patch didn't fit;
 * `stopping` is once the setup program runs, and `stoppingWithoutReopen` when the helper that
 * reopens the app afterwards couldn't start.
 */
export type UpdateInstallStage =
  | 'preparing'
  | 'elevating'
  | 'applying'
  | 'downloadingWhole'
  | 'stopping'
  | 'stoppingWithoutReopen';

/** How the last update ended (Windows), told once by the app that runs afterwards. */
export type UpdateOutcome =
  | { kind: 'updated'; version: string }
  | {
      kind: 'failed';
      version: string;
      /** Where the setup program stopped: `in_use`, `app_running`, `runtime`, … */
      stage: string;
      /** Whether files in the installation folder had begun to change. */
      changed: boolean;
      detail: string;
    };

/** Where to save a backup, and whether the person already agreed to replace that file. */
export interface BackupDestination {
  path: string;
  replaces: boolean;
}

export interface QuitRequest {
  /** ⌥⌘Q: stop every account, then quit. */
  stopAll: boolean;
}

/** Where the app runs from on macOS, which decides whether it can replace itself. */
export interface AppLocation {
  /** The app on disk (the original of a translocated copy). */
  path: string;
  /** macOS runs a randomized read-only copy of it (App Translocation). */
  isTranslocated: boolean;
  /** The folder the app runs from can be written; never for a translocated copy. */
  isWritable: boolean;
  /**
   * The app in an Applications folder: where moving it puts it (`move`), or the copy already
   * there that opens instead (`open`); null otherwise.
   */
  applications: string | null;
  /** What `moveToApplications` does from here, as the shell decided. */
  settle: Settle;
}

/**
 * How the app gets into an Applications folder: `move` copies it into `applications` and opens
 * it from there; `reopen` opens a copy already there again, which macOS still runs as just
 * downloaded; `open` opens the same or newer version already at `applications` and leaves this
 * copy alone; with `manual` the app can't do it itself.
 */
export type Settle = 'move' | 'reopen' | 'open' | 'manual';

/**
 * The background service, while the launch is blocked: `accounts` is null for a service of
 * another version, whose accounts can't be counted.
 */
export type GateService =
  | { state: 'none' }
  | { state: 'running'; accounts: number | null }
  | { state: 'unreachable' };

/** A native menu item the interface acts on; see `app/menuActions.ts`. */
export type MenuRequest = { action: string; slot?: number };

/** Where the notice window sends the main one: what a card is about, or its settings. */
export type NoticePlace = DeskNoticePlace | { kind: 'notificationSettings' };

/**
 * One item dropped on the window. The desktop shell hands over paths only; a browser hands over
 * the file itself and no path.
 */
export interface DroppedFile {
  /** Absolute, as this computer names it. */
  path: string | null;
  file: File | null;
  name: string;
}

/** Where the pointer is during a drag, in CSS pixels from the page's top left corner. */
export interface DropPosition {
  x: number;
  y: number;
}

/** `over` comes with every move of the pointer; a browser's played drops have no position. */
export type FileDropEvent =
  | { phase: 'enter'; position?: DropPosition }
  | { phase: 'over'; position: DropPosition }
  | { phase: 'leave' }
  | { phase: 'drop'; files: readonly DroppedFile[]; position?: DropPosition };

/** What this window is when it shows another computer (`docs/desktop.md`, 外接視窗). */
export interface LinkedWindowInfo {
  /** The plugin that opened it, in the app's language. */
  plugin: string;
  icon: PluginImage | null;
  title: string;
  /** Whose computer it shows. */
  bannerLabel: string;
  /** This computer's own settings, which the window follows instead of the other one's. */
  appearance: Appearance;
  language: LanguagePreference;
}

/** Both halves of the IPC seam. */
export interface Connection {
  client: DaemonClient;
  host: HostBridge;
}

/**
 * The window's own frame, for the caption buttons the page draws where the system draws none
 * (Windows). Closing the main window hides it, as the system's button would.
 */
export interface WindowFrameHost {
  minimize(): Promise<void>;
  toggleMaximize(): Promise<void>;
  close(): Promise<void>;
  /** Hears whether the window fills the screen, now and whenever that changes. */
  onMaximizedChange(listener: (isMaximized: boolean) => void): Unsubscribe;
}

/** What the app shell (Tauri) provides beyond the daemon: dialogs, Finder, windows. */
/** What a dropped picture is for, which decides how large it may be. */
export type DroppedPictureUse = 'avatar' | 'wallpaper';

export interface HostBridge {
  readonly appVersion: string;
  /** The interface painted its first frame; the shell may show the window now. */
  ready(): void;
  /** Returns null when the person cancels. */
  pickFolder(): Promise<string | null>;
  pickBackupFile(): Promise<string | null>;
  chooseBackupDestination(suggestedName: string): Promise<BackupDestination | null>;
  pickAccountArchive(): Promise<string | null>;
  /** A private key file for an SSH server; only its path, which the daemon reads once. */
  pickSshKey(): Promise<string | null>;
  /**
   * A PNG, JPEG or WebP picture for the developer's profile; only its path, which the daemon
   * reads and checks.
   */
  pickAvatarImage(): Promise<string | null>;
  chooseAccountArchiveDestination(suggestedName: string): Promise<BackupDestination | null>;
  /**
   * The bytes of a picture dropped on the window, by the path its drop reported (the shell hands
   * over paths only). Only a path of the latest drop, naming a regular file that starts like a
   * PNG, JPEG, WebP, GIF or HEIC image, of at most 10 MiB for an avatar or 50 MiB for the
   * wallpaper; anything else is refused.
   */
  readDroppedImage(path: string, purpose?: DroppedPictureUse): Promise<Blob>;
  /**
   * The bytes of any file dropped on the window, by the path its drop reported, to attach to a
   * message. Only a path of the latest drop, naming a regular file of at most 30 MiB; refused
   * as `invalid_request` with `reason` `folder` or `tooLarge`, a missing one as `not_found`.
   */
  readDroppedFile(path: string): Promise<Blob>;
  /**
   * The bytes of a picture (PNG, JPEG, GIF or WebP) at `path`, a path of `instance`'s Linux, for
   * the app's own viewer. Only one really inside a folder shared with that account, links
   * followed, else `folder_not_shared`; a missing one is `not_found`, and `invalid_request` says
   * with `reason` that it is `tooLarge` or `notPicture`, or `unreadable`: only this one does not
   * open, while a folder kept from the app is `folder_access_denied`.
   */
  readSharedImage(instance: string, path: string): Promise<Blob>;
  /**
   * Puts a PNG on this computer's clipboard, only as the person asks for it. One past the limits
   * is refused as `invalid_request` with `reason` `tooLarge`.
   */
  copyImage(png: Uint8Array): Promise<void>;
  /** Asks where and saves an image there. Resolves to the path, or null when cancelled. */
  saveImage(suggestedName: string, data: Uint8Array): Promise<string | null>;
  /**
   * Selects a file or folder of this computer in its file manager. With `within`, only one
   * really inside one of those folders, links followed, else `folder_not_shared`.
   */
  revealInFinder(path: string, within?: readonly string[]): Promise<void>;
  openSystemSettings(pane: SystemSettingsPane): Promise<void>;
  /**
   * Windows: turns on Windows Hypervisor Platform after the administrator prompt. Can take
   * minutes; Windows needs a restart before it works.
   */
  enableHypervisorPlatform(): Promise<EnableHypervisorResult>;
  /** Windows: restarts the PC. Only after the person confirmed it. */
  restartWindows(): Promise<void>;
  /** Opens an http(s) link in the default browser. Never one of an account's: `browser.open`. */
  openExternal(url: string): Promise<void>;
  /**
   * Opens a file or folder an account's Linux path names in this computer's editor, at `line`
   * when given. Only inside a folder shared with that account (`folder_not_shared`); a missing
   * one is `not_found`. With `within`, also only inside one of those folders of this computer,
   * as `revealInFinder` does.
   */
  openInEditor(
    instance: string,
    path: string,
    line?: number,
    within?: readonly string[],
  ): Promise<void>;
  copyText(text: string): Promise<void>;
  getLaunchAtLogin(): Promise<boolean>;
  setLaunchAtLogin(enabled: boolean): Promise<void>;
  isVoiceOverRunning(): Promise<boolean>;
  /** Brings the window forward, for a dialog that needs the person's attention. */
  showWindow(): Promise<void>;
  /**
   * The number on the app's Dock icon; null takes it away. While the Dock icon is hidden
   * (macOS, 「在背景執行時隱藏 Dock 圖示」), the menu bar icon shows it instead.
   */
  setBadgeCount(count: number | null): Promise<void>;
  /** Bounces the Dock icon once, for what the notice window cannot say. */
  requestAttention(): Promise<void>;
  /** macOS: whether the menu bar's item that opens the last closed conversation has one to open. */
  setCanReopen(canReopen: boolean): Promise<void>;
  /** macOS: whom the menu bar's item for a new conversation opens one with. */
  setNewTab(provider: Provider): Promise<void>;
  /**
   * Where the person asked to go from the notice window, given once; null when nowhere. Not in a
   * linked window.
   */
  takeNoticePlace(): Promise<NoticePlace | null>;
  /** The person asked to go somewhere from the notice window: `takeNoticePlace` says where. */
  onNoticeOpen(listener: () => void): Unsubscribe;
  /**
   * Quits the app. With `stopAll`, every account and the background service stop first;
   * resolves only if that fails.
   */
  quit(request: QuitRequest): Promise<void>;
  /**
   * Installs the update the background service downloaded and verified: the shell stops the
   * accounts and the background service, replaces the app, and opens the new version. Resolves
   * only if that fails before the app quits.
   */
  installUpdate(): Promise<void>;
  /** Windows: each step of `installUpdate` before the app quits. */
  onUpdateInstallStage(listener: (stage: UpdateInstallStage) => void): Unsubscribe;
  /** How the last update ended, once per launch; null when there is nothing to tell. */
  updateOutcome(): Promise<UpdateOutcome | null>;
  /** Where the app runs from; null on Windows, or when it doesn't run from an app bundle. */
  appLocation(): Promise<AppLocation | null>;
  /**
   * macOS: the place this launch refused to start from (outside the Applications folder), when
   * it did; the shell then started nothing and only moving the app is left. Null otherwise.
   */
  launchBlocked(): Promise<AppLocation | null>;
  /** While the launch is blocked: whether a background service runs, and how many accounts. */
  launchBlockedService(): Promise<GateService>;
  /**
   * Moves the app into the Applications folder and opens it from there, or does what else
   * `settle` says. Like installing an update, it stops the accounts and the background service
   * first. The app quits before this resolves; it rejects when moving fails, with
   * `app_move_failed` and the reason `service_unreachable` when a background service holds the
   * data folder but doesn't answer.
   */
  moveToApplications(): Promise<void>;
  /**
   * For a background service that stopped answering: stops it, only once the shell has verified
   * it is this app's own, run by this person, and starts it again. Running accounts stop.
   * Resolves once it answers; can take up to about 45 seconds.
   */
  restartBackgroundService(): Promise<void>;
  /** Opens the folder of the app's and the background service's logs in Finder or Explorer. */
  revealLogs(): Promise<void>;
  /**
   * macOS: opens the third-party license texts the app carries in the default text viewer.
   * Rejects with `not_found` when this build has none (Windows, development builds).
   */
  openLicenses(): Promise<void>;
  /**
   * Gathered by the shell alone, so it works while the background service doesn't answer: the
   * versions, the system, the service's process and the latest log lines, personal details
   * masked. Plain text of at most about 256 KiB.
   */
  collectDiagnostics(): Promise<string>;
  /** ⌘Q, ⌥⌘Q, or the menu bar extra's Quit; the app decides what to do. */
  onQuitRequested(listener: (request: QuitRequest) => void): Unsubscribe;
  /** A native menu item for the interface was chosen. */
  onMenuAction(listener: (request: MenuRequest) => void): Unsubscribe;
  /** Files dragged over the window from this computer, and dropped on it. */
  onFileDrop(listener: (event: FileDropEvent) => void): Unsubscribe;
  readonly windowFrame: WindowFrameHost;
  /** What this window is when it shows another computer; null in Claude Manager itself. */
  linkedWindow(): Promise<LinkedWindowInfo | null>;
  /** The person is done with a linked window: it closes, and its connection with it. */
  endLinkedWindow(): Promise<void>;
}
