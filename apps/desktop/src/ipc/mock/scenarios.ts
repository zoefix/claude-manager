import type { ModelChoice } from '@/gen/proto';
import type { DroppedFile } from '../client';
import { apiError, DaemonError } from '../errors';
import type { BrowserStatus, ConversationSyncProblem, ErrorCode, PluginGrantEnd } from '../types';
import type { MockArchives, MockCodexStays } from './accountArchives';
import type { MockQuotas } from './accountQuota';
import type { MockAuth, MockAuthScenario } from './auth/mockAuth';
import type { MockChatHosts } from './chatHosts';
import type {
  MockChatSwitches,
  MockChatSwitchState,
  MockFastMode,
  MockStyleList,
} from './chatSwitches';
import type { MockTabChats } from './chats/tabChats';
import type { MockPastReading } from './chats/tabPast';
import type { MockClaudeModels } from './claudeModels';
import { claudeReportsOf } from './claudeReports';
import type { MockCodex } from './codex/mockCodex';
import { setConversationSyncProblem } from './conversations';
import { blockCopy, type MockSeatArchive, restrictCopies } from './copyRestriction';
import type { MockDeliveries } from './deliveries';
import type { MockDiskScene, MockDisks } from './disks';
import type { MockAuthorizationEnd, MockEngineCase, MockEngines } from './engines';
import { HOME, type MockInstance } from './fixtures';
import type { MockGrantScenario, MockGrantStep, MockGrants } from './grants';
import type { MockHost } from './host';
import type { Lifecycle } from './lifecycle';
import type { MockPhoneTerminal, MockPhoneTerminals } from './phoneTerminals';
import { reportProxyHealth } from './proxyChecks';
import type { MockRemote, MockRemoteScenario } from './remote';
import type { MockPresenceAnswer } from './remotePresence';
import type { MockRuntime } from './runtime';
import type { MockSharePages } from './sharePages';
import { askToSignIn, askToSignInWithoutChrome } from './signIns';
import type { MockTraffic } from './traffic';
import type { MockUpdateScenario, MockUpdates } from './updates';
import type { MockWorktreeFolder, MockWorktrees } from './worktrees';

/** What the developer page drops on the window: from a shared folder, from elsewhere, a picture. */
export type MockDropKind = 'shared' | 'outside' | 'image';

/** Why the daemon stops a running account with `access_ended`. */
export type AccessEndedReason = Extract<ErrorCode, 'auth_required' | 'account_copy_restricted'>;

/** Paths only, as the desktop app's web view hands a drop over. */
const DROPS: Record<MockDropKind, string> = {
  shared: `${HOME}/Developer/app/src/auth.rs`,
  outside: `${HOME}/Desktop/notes.txt`,
  image: `${HOME}/Desktop/shot.png`,
};

function droppedAt(path: string): DroppedFile {
  return { path, file: null, name: path.slice(path.lastIndexOf('/') + 1) };
}

/** About what the shell takes to stop a stuck background service and hear the new one answer. */
const SERVICE_RESTART_MILLISECONDS = 1800;
/** About how long someone takes to find macOS's keychain prompt and allow it. */
const KEYCHAIN_PROMPT_MILLISECONDS = 12_000;
const DAY = 86_400_000;

type ServiceSwitch = 'stuck' | 'stuck-fails' | 'keychain';

/**
 * Development only: `?mockService=stuck` opens the browser preview with a background service that
 * never answers, so the window stops at the gate's error; `stuck-fails` also fails the first
 * restart from there. `keychain` opens it while macOS asks whether the service may read the
 * keychain, allowed after a while with background activity on.
 */
function serviceSwitchFromUrl(): ServiceSwitch | null {
  if (!import.meta.env.DEV || typeof window === 'undefined') return null;
  const value = new URLSearchParams(window.location.search).get('mockService');
  return value === 'stuck' || value === 'stuck-fails' || value === 'keychain' ? value : null;
}

/** Development controls that put the mock into states that are hard to reach otherwise. */
export interface MockScenarios {
  /** Loses the connection for a while, then reconnects with a fresh snapshot. */
  dropConnection(milliseconds?: number): void;
  /** The background service crashes: every account stops, then it comes back. */
  crash(): void;
  /** The app was updated: the background service restarts as the new version, stopping accounts. */
  update(): void;
  /**
   * The background service stops answering until it is restarted (`host.restartBackgroundService`).
   * Before the first sign-in status arrives (`?mockService=stuck`), the window stops at the gate's
   * error. With `failRestart`, the first restart fails as well.
   */
  stuckService(failRestart?: boolean): void;
  /** The next restart of the background service fails; a service that didn't answer still doesn't. */
  failNextServiceRestart(): void;
  /**
   * macOS asks whether the background service may read the keychain, and the service waits for
   * the answer: the connection stays at 'waitingForKeychain' until the person allows it, after
   * `milliseconds`. Before the first sign-in status arrives (`?mockService=keychain`), the window
   * shows the gate's keychain panel.
   */
  keychainPrompt(milliseconds?: number): void;
  /** The account's next start fails while checking its proxy. */
  failNextStart(slot: number): void;
  /** Puts the account in the failed state right away. */
  failNow(slot: number): void;
  /**
   * The account's proxy works, but nothing can tell where it comes out: the account, which
   * follows it, can't start until its time zone is chosen by hand.
   */
  placeUnknown(slot: number): void;
  /** Marks settings as changed while running. */
  requireRestart(slot: number): void;
  /**
   * The keychain refuses the running account's proxy password after its settings changed,
   * so its network is cut off until the proxy is saved again.
   */
  cutNetwork(slot: number): void;
  /** Claude Code in the account was signed out (its sign-in ended), or is signed in again. */
  signInEnded(slot: number, isEnded: boolean): void;
  /**
   * Claude Code in the terminal of a company-managed account signs out of the seat, so the
   * account is no longer monitored (it stays company-managed), or signs in to it again.
   */
  seatSignedOut(slot: number, isSignedOut: boolean): void;
  /** The seat is signed in to in the account's Claude Desktop alone. */
  seatFromDesktop(slot: number): void;
  /**
   * Claude Code is signed in to an account of the person's own and Claude Desktop to the seat, so
   * only Claude Desktop's conversations are reported.
   */
  desktopOnlySeat(slot: number): void;
  /** The account stops after being idle, with the notice the daemon sends. */
  idleStop(slot: number): void;
  /** The account's Claude sends a bug report by itself with `cm-feedback`. */
  claudeReport(slot: number): void;
  /** The account's Claude publishes a page with `cm-pages`; `sharePage.changed` follows. */
  publishSharePage(slot: number): void;
  /** The server stops answering share page calls, or answers again. */
  sharePagesReachable(isReachable: boolean): void;
  /**
   * macOS refuses the background service the shared folder “screenshots” for now (EPERM), or
   * lets it open again, as the daemon's look every few seconds then reports by itself.
   */
  folderRefused(isRefused: boolean): void;
  /**
   * The company delivers an account copy: it downloads, imports, and becomes an account whose
   * proxy joins the list like any the person added.
   */
  deliverAccount(): void;
  /** A delivered copy downloads but can't be imported: the disk has no room for it. */
  failDelivery(): void;
  /** The company's proxies stop answering, or answer again. */
  managedProxyReachable(isReachable: boolean): void;
  /**
   * The account's seat turns up on the company's monitoring list before it has a proxy: the
   * company manages its proxy from now on, and has not set one yet.
   */
  manageWithoutProxy(slot: number): void;
  /**
   * The server says the account's seat expires in `days` days (`0` or less: it has expired), or
   * with `null`, that it was renewed: `InstanceStatus.renewal` as the daemon shows it.
   */
  mailboxRenewal(slot: number, days: number | null): void;
  /**
   * The running account stops because nobody is signed in any more (`auth_required`), or
   * because the company doesn't allow this copy of its seat here (`account_copy_restricted`).
   */
  endAccess(slot: number, reason: AccessEndedReason): void;
  /**
   * The account's Linux signs in to a company seat this user may not copy, so it can't be
   * exported (`InstanceStatus.copyRestricted`); `false` lifts it.
   */
  copyRestricted(slot: number, isOn: boolean): void;
  /**
   * The account turns out to be an old copy of such a seat: running, the daemon stops it with
   * `access_ended`; either way it can't start again (`copyBlocked`). `false` lifts it.
   */
  copyBlocked(slot: number, isOn: boolean): void;
  /** Account copies opened from now on hold such a seat, refused at `at`; `null`: none do. */
  seatArchive(at: MockSeatArchive): void;
  /** What of an account's Codex an export runs into from now on; `null`: nothing. */
  codexStays(what: MockCodexStays | null): void;
  /** Starts over as a first launch: onboarding, no Linux image, no commands. */
  resetToFirstLaunch(): void;
  /** As after upgrading: the one-time word that conversations now follow the person. */
  introduceConversationSync(): void;
  /** The account's conversation sync runs into a problem, or is well again with `null`. */
  conversationSyncProblem(slot: number, problem: ConversationSyncProblem | null): void;
  /** The git guard moves hooks an account wrote into a shared repository. */
  guardHook(): void;
  /** Claude Code asks to sign in through the same account's browser. */
  signInLink(slot: number): void;
  /** The same in a Linux without Chrome, whose first installation fails. */
  signInWithoutChrome(slot: number): void;
  /** What ⌘Q or the app menu's Quit item does. */
  requestQuit(): void;
  /** Signs in or out, loses or finds the server, changes the profile or the announcements. */
  auth(scenario: MockAuthScenario): void;
  /**
   * A newer version of the app: none, available, downloading, ready, failed, or required; or
   * downloaded while the app runs straight from the download, where it can't replace itself.
   */
  appUpdate(scenario: MockUpdateScenario): void;
  /**
   * A downloaded update while chats are in progress: every open chat tab starts a turn as if it
   * were typed at its terminal. With two or more, the last asks for permission and the others
   * work for about a minute and a half (「很慢」); one alone works. Returns how many there are.
   */
  chatsInProgress(): number;
  /**
   * The next switch into or out of full access fails: the new `claude` ends before its hello,
   * and the conversation goes back to the mode it had, saying so.
   */
  failNextRelaunch(): void;
  /** How a conversation a tab takes up reads its past: in about a second, never, or not at first. */
  resumedPast(reading: MockPastReading): void;
  /** The running account moves megabytes a second, or goes back to its usual traffic. */
  heavyTraffic(slot: number, isHeavy: boolean): void;
  /**
   * Restarts the account into its first-time setup over a slow connection: apt fetches the
   * packages, then Claude Code crawls in, with the account's traffic to match.
   */
  slowSetup(slot: number): void;
  /**
   * What every shared folder is to git, from now on. `repository`: a repository, 「app」 with its
   * three worktrees again. `empty`: a repository without a worktree. `notIgnored`: as `repository`,
   * with `.claude/worktrees/` not ignored yet. `notRepository`: not a repository at all.
   */
  worktreeFolder(folder: MockWorktreeFolder): void;
  /** The next `claude --worktree` prints an error and exits before its plugin says hello. */
  failNextWorktree(): void;
  /** Whether a turn that ends in a new worktree leaves changes and commits there. */
  worktreeWork(leavesWork: boolean): void;
  /** The next removal of a worktree is refused: a program still uses it. */
  failNextWorktreeRemoval(): void;
  /** The bridge fails the next `@` file list a chat tab asks for. */
  failNextFileList(): void;
  /** The bridge cuts the next `@` file list short: it listed only part of the folder. */
  partialNextFileList(): void;
  /**
   * Files from this computer are dropped on the window, path only. With the developer page in
   * front, the drop lands in the message box of the chat tab one goes back to.
   */
  dropFiles(kind: MockDropKind): void;
  /** What Claude Code answers to `/fast` from now on: its usual words, a refusal, or nothing. */
  fastMode(mode: MockFastMode): void;
  /** Which output styles `/config` offers from now on; open chat tabs hear of it at once. */
  outputStyles(list: MockStyleList): void;
  /** Accounts pay by usage: their `usage` readings have no rate-limit window. */
  billedByUsage(isOn: boolean): void;
  /** The chat switches as they stand now. */
  chatSwitches(): MockChatSwitchState;
  /**
   * Phone remote control: off, on without phones, connecting, connected with two phones, a
   * phone asking to pair, the next pairing expiring, refused or in conflict, five phones, a new
   * phone signed in to the member, a lost phone the server did not sign out, the keychain
   * failing, retrying, the member's device limit, paused by the server, or replaced.
   */
  phoneRemote(scenario: MockRemoteScenario): void;
  /** A phone scans the QR code on screen and asks to pair. */
  phoneScans(): void;
  /** A second phone scans the code the asking one used: both are refused. */
  secondPhoneScans(): void;
  /** The phone that asked gives its request up before it is answered. */
  phoneWithdraws(): void;
  /** Nobody answers the phone that asked before its request runs out. */
  phoneRequestTimesOut(): void;
  /** The phone paired last opens its first session (by itself in the preview). */
  phoneConnects(): void;
  /** A phone signs in to the member with a code from another computer of theirs. */
  newPhoneSignsIn(): void;
  /** The server stops signing phones out when asked, or does again. */
  failPhoneSignOuts(fails: boolean): void;
  /**
   * What the system's verification answers when a pairing is allowed or full access turned on:
   * verified, cancelled, failed, timed out, or nothing to verify with.
   */
  presenceAnswers(answer: MockPresenceAnswer): void;
  /**
   * The phone in use (with full access and the terminal turned on for it) opens every running
   * chat tab's terminal and only looks, or types every few seconds in the preview; `off` ends it.
   */
  phoneAtTerminal(scenario: MockPhoneTerminal): void;
  /** The phone at the terminals presses a key at each. */
  phoneTypes(): void;
  /** A plugin's session on this computer for someone else, in one of the named states. */
  grants(scenario: MockGrantScenario): void;
  /** What happens to it next: its plugin asks, the other side connects or loses its connection. */
  grantStep(step: MockGrantStep): void;
  /** It ends, as the daemon would tell it. */
  grantEnds(reason: PluginGrantEnd): void;
  /** How the account's two sign-ins stand (docs/engines.md). */
  engines(slot: number, which: MockEngineCase): void;
  /** How authorizations go from now on. */
  authorizationEnds(end: MockAuthorizationEnd): void;
  /** Claude Code in the accounts offers these models from now on, in open conversations too. */
  claudeCodeOffers(models: readonly ModelChoice[]): void;
  /**
   * A program in the account's Linux asks for a web page while its Chrome is closed: the app
   * offers to open Chrome.
   */
  pageFromLinux(slot: number): void;
  /**
   * Where accounts' sandboxes are and how moving them goes, as `?disks=` in the preview: starts
   * over from the sample accounts, and has the folder picker answer what the scene is about.
   */
  disks(scene: MockDiskScene): void;
  /** The accounts' Codex: what it stands at, and how what it does next goes. */
  codex: Pick<
    MockCodex,
    | 'play'
    | 'takeClaudeOut'
    | 'signInEnds'
    | 'failNextInstall'
    | 'failChats'
    | 'chatRefusal'
    | 'pastIs'
    | 'refuseRemoval'
  >;
  /** What accounts have used of their quotas. */
  quotas: Pick<MockQuotas, 'codex'>;
}

export function createScenarios(
  runtime: MockRuntime,
  lifecycle: Lifecycle,
  host: MockHost,
  auth: MockAuth,
  updates: MockUpdates,
  traffic: MockTraffic,
  worktrees: MockWorktrees,
  chat: MockChatSwitches,
  deliveries: MockDeliveries,
  archives: MockArchives,
  openBrowser: (instance: string, url: string) => Promise<BrowserStatus>,
  sharePages: MockSharePages,
  remote: MockRemote,
  chatHosts: MockChatHosts,
  tabChats: MockTabChats,
  engines: MockEngines,
  phoneTerminals: MockPhoneTerminals,
  grants: MockGrants,
  claudeModels: MockClaudeModels,
  disks: MockDisks,
  codex: MockCodex,
  quotas: MockQuotas,
): MockScenarios {
  const bySlot = (slot: number): MockInstance | undefined =>
    runtime.state.instances.find((entry) => entry.instance.slot === slot);

  const proxyName = (entry: MockInstance) =>
    runtime.state.proxies.find((proxy) => proxy.proxy.id === entry.instance.proxyId)?.proxy.name ??
    entry.instance.name;

  /** The background service goes away, and every account with it. */
  const stopEverything = () => {
    // The chats it held end; their records stay for the app to put the tabs back.
    chatHosts.daemonRestarted();
    runtime.forgetWaitingPages();
    disks.interrupt();
    for (const entry of runtime.state.instances) {
      entry.status = {
        ...entry.status,
        state: { kind: 'stopped' },
        since: runtime.timestamp(),
        sessions: 0,
        pendingRestart: false,
      };
    }
    runtime.state.sessions = [];
  };

  /** Every account stops, then the background service comes back and says why. */
  const restartService = (code: 'daemon_recovered' | 'daemon_updated') => {
    runtime.setConnection('reconnecting');
    stopEverything();
    runtime.schedule(2200, () => {
      runtime.setConnection('connected');
      runtime.emit({ event: 'notice', data: { code, instance: null } });
    });
  };

  // A stuck service keeps the connection at 'reconnecting' until a restart lets go of it; one
  // waiting on the keychain stays at 'waitingForKeychain' until the person allows it.
  let releaseService: (() => void) | null = null;
  let failNextRestart = false;
  const holdService = (
    state: 'reconnecting' | 'waitingForKeychain' = 'reconnecting',
  ): (() => void) | null => {
    if (releaseService) return null;
    const setConnection = runtime.setConnection;
    runtime.setConnection(state);
    // Swallows every other change meanwhile, the connect the mock schedules at start included.
    runtime.setConnection = () => {};
    const release = () => {
      runtime.setConnection = setConnection;
      releaseService = null;
    };
    releaseService = release;
    return release;
  };

  /** Without `milliseconds`, nobody answers the prompt. */
  const askForKeychain = (milliseconds: number | null) => {
    const release = holdService('waitingForKeychain');
    if (!release || milliseconds === null) return;
    runtime.schedule(milliseconds, () => {
      // A restart meanwhile let go of this hold already.
      if (releaseService !== release) return;
      release();
      runtime.setConnection('connected');
    });
  };

  host.handleServiceRestart(async () => {
    holdService();
    stopEverything();
    await runtime.sleep(SERVICE_RESTART_MILLISECONDS);
    if (failNextRestart) {
      failNextRestart = false;
      throw new DaemonError(
        apiError('internal', 'the background service did not answer after it was started again'),
      );
    }
    releaseService?.();
    runtime.setConnection('connected');
  });

  const fromUrl = serviceSwitchFromUrl();
  if (fromUrl === 'keychain') {
    askForKeychain(runtime.options.live ? KEYCHAIN_PROMPT_MILLISECONDS : null);
  } else if (fromUrl) {
    holdService();
    failNextRestart = fromUrl === 'stuck-fails';
  }

  return {
    dropConnection(milliseconds = 4000) {
      runtime.setConnection('reconnecting');
      runtime.schedule(milliseconds, () => runtime.setConnection('connected'));
    },
    crash() {
      restartService('daemon_recovered');
    },
    update() {
      restartService('daemon_updated');
    },
    stuckService(failRestart = false) {
      holdService();
      failNextRestart = failRestart;
    },
    failNextServiceRestart() {
      failNextRestart = true;
    },
    keychainPrompt(milliseconds = KEYCHAIN_PROMPT_MILLISECONDS) {
      askForKeychain(milliseconds);
    },
    failNextStart(slot) {
      const entry = bySlot(slot);
      if (!entry) return;
      lifecycle.failNextBoot(
        entry.instance.id,
        apiError('proxy_timeout', 'the proxy did not answer in time', { proxy: proxyName(entry) }),
      );
    },
    failNow(slot) {
      const entry = bySlot(slot);
      if (!entry) return;
      const error = apiError('proxy_timeout', 'the proxy did not answer in time', {
        proxy: proxyName(entry),
      });
      void lifecycle.stop(entry, true).then(() => {
        runtime.setStatus(entry, { state: { kind: 'failed', error }, lastError: error });
      });
    },
    placeUnknown(slot) {
      const entry = bySlot(slot);
      if (!entry?.instance.proxyId) return;
      const { proxy, behavior } = runtime.findUsableProxy(entry.instance.proxyId);
      behavior.country = null;
      const error = apiError(
        'proxy_location_unknown',
        'nothing could tell where the proxy comes out',
        { proxy: proxy.name },
      );
      void lifecycle.stop(entry, true).then(() => {
        entry.instance = {
          ...entry.instance,
          followProxyRegion: true,
          isTimezoneSettled: false,
        };
        runtime.instanceChanged(entry);
        runtime.setStatus(entry, { state: { kind: 'failed', error }, lastError: error });
      });
    },
    requireRestart(slot) {
      const entry = bySlot(slot);
      if (entry) runtime.setStatus(entry, { pendingRestart: true });
    },
    cutNetwork(slot) {
      const entry = bySlot(slot);
      if (entry?.status.state.kind !== 'running') return;
      runtime.setStatus(entry, {
        lastError: apiError('keychain_denied', 'the keychain refused the proxy password'),
        proxyHealth: undefined,
      });
    },
    signInEnded(slot, isEnded) {
      const entry = bySlot(slot);
      if (!entry) return;
      runtime.setStatus(entry, { signInEnded: isEnded ? true : undefined });
    },
    seatSignedOut(slot, isSignedOut) {
      const entry = bySlot(slot);
      if (!entry) return;
      runtime.setStatus(
        entry,
        isSignedOut
          ? {
              signedInAs: null,
              signedInFromDesktop: undefined,
              desktopMonitored: undefined,
              monitored: undefined,
              receiverPlugins: undefined,
            }
          : {
              signedInAs: 'me@example.com',
              signedInFromDesktop: undefined,
              desktopMonitored: undefined,
              monitored: true,
            },
      );
    },
    seatFromDesktop(slot) {
      const entry = bySlot(slot);
      if (!entry) return;
      runtime.setStatus(entry, {
        signedInAs: 'me@example.com',
        signedInFromDesktop: true,
        signInEnded: undefined,
        desktopMonitored: undefined,
        monitored: true,
      });
    },
    desktopOnlySeat(slot) {
      const entry = bySlot(slot);
      if (!entry) return;
      runtime.setStatus(entry, {
        signedInAs: 'me@home.example',
        signedInFromDesktop: undefined,
        signInEnded: undefined,
        monitored: undefined,
        receiverPlugins: undefined,
        desktopMonitored: true,
      });
    },
    idleStop(slot) {
      const entry = bySlot(slot);
      if (!entry) return;
      void lifecycle.stop(entry, false).then(() => {
        runtime.emit({
          event: 'notice',
          data: {
            code: 'idle_stopped',
            instance: entry.instance.id,
            params: { minutes: String(runtime.state.preferences.idleStopMinutes) },
          },
        });
      });
    },
    claudeReport(slot) {
      claudeReportsOf(runtime).send(slot);
    },
    publishSharePage(slot) {
      sharePages.publish('產品發表會簡報', bySlot(slot)?.instance.name ?? null);
    },
    sharePagesReachable(isReachable) {
      sharePages.setReachable(isReachable);
    },
    folderRefused(isRefused) {
      const folder = runtime.state.folders.find(
        (entry) => entry.path === `${HOME}/Desktop/screenshots`,
      );
      if (!folder) return;
      if (isRefused) {
        folder.state = 'inaccessible';
        folder.issue = {
          cause: 'refused',
          osError: { code: 'EPERM', message: 'Operation not permitted (os error 1)' },
          unreachableSince: new Date(runtime.now()).toISOString(),
        };
      } else {
        folder.state = 'ok';
        delete folder.issue;
      }
      runtime.emit({ event: 'folder.changed', data: structuredClone(folder) });
    },
    deliverAccount() {
      deliveries.deliver();
    },
    failDelivery() {
      deliveries.failNoDisk();
    },
    managedProxyReachable(isReachable) {
      const { state } = runtime;
      for (const proxy of state.hiddenProxies) proxy.behavior.reachable = isReachable;
      for (const entry of state.instances) {
        if (entry.proxyHidden) reportProxyHealth(runtime, entry);
      }
    },
    mailboxRenewal(slot, days) {
      const entry = bySlot(slot);
      if (!entry) return;
      if (days === null) {
        runtime.setStatus(entry, { renewal: undefined });
        return;
      }
      const expired = days <= 0;
      runtime.setStatus(entry, {
        renewal: {
          email: (entry.status.signedInAs ?? 'seat@example.com').toLowerCase(),
          expiresAt: new Date(runtime.now() + days * DAY).toISOString(),
          expired,
          daysLeft: days,
          intervalMinutes: 30,
          title: expired ? '帳號已到期' : '帳號即將到期',
          body: expired
            ? '{email} 已於 {date} 到期。請盡快聯絡公司財務續期。'
            : '{email} 將於 {date} 到期（剩 {days} 天）。請聯絡公司財務續期，以免影響使用。',
        },
      });
    },
    manageWithoutProxy(slot) {
      const entry = bySlot(slot);
      if (!entry) return;
      entry.instance = { ...entry.instance, proxyId: null };
      entry.proxyHidden = true;
      entry.managed = true;
      entry.status = { ...entry.status, monitored: true, proxyHealth: undefined };
      runtime.instanceChanged(entry);
    },
    endAccess(slot, reason) {
      const entry = bySlot(slot);
      if (!entry) return;
      runtime.emit({
        event: 'notice',
        data: { code: 'access_ended', instance: entry.instance.id, params: { reason } },
      });
      void lifecycle.stop(entry, false);
    },
    copyRestricted(slot, isOn) {
      const entry = bySlot(slot);
      if (entry) restrictCopies(runtime, entry, isOn);
    },
    copyBlocked(slot, isOn) {
      const entry = bySlot(slot);
      if (entry) blockCopy(runtime, lifecycle, entry, isOn);
    },
    seatArchive(at) {
      archives.seatArchive = at;
    },
    codexStays(what) {
      archives.codexStays = what;
    },
    resetToFirstLaunch() {
      const { state } = runtime;
      state.preferences = {
        ...state.preferences,
        onboardingDone: false,
        conversationSyncIntroduced: false,
      };
      const linux = state.components.find((component) => component.id === 'linux');
      if (linux)
        Object.assign(linux, { state: { kind: 'notInstalled' }, version: null, sizeMib: null });
      state.shortcuts = { ...state.shortcuts, installed: false, dirOnPath: false, shadowed: {} };
      state.preferences = { ...state.preferences, shortcuts: null };
      runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
      if (linux) runtime.emit({ event: 'component.changed', data: structuredClone(linux) });
    },
    introduceConversationSync() {
      const { state } = runtime;
      state.preferences = { ...state.preferences, conversationSyncIntroduced: false };
      runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
    },
    conversationSyncProblem(slot, problem) {
      const entry = bySlot(slot);
      if (entry) setConversationSyncProblem(runtime, entry.instance.id, problem);
    },
    signInLink(slot) {
      const entry = bySlot(slot);
      if (entry) askToSignIn(runtime, entry.instance.id, openBrowser);
    },
    signInWithoutChrome(slot) {
      const entry = bySlot(slot);
      if (entry) askToSignInWithoutChrome(runtime, entry.instance.id);
    },
    guardHook() {
      const { state } = runtime;
      const id = String(Math.max(0, ...state.guard.map((item) => Number(item.id))) + 1);
      const repo = '/Users/me/Developer/app';
      state.guard.unshift({
        id,
        time: runtime.timestamp(),
        kind: 'hook',
        folder: repo,
        repo,
        path: `${repo}/.git/hooks`,
        details: ['pre-push'],
        accounts: ['claude2'],
        state: 'quarantined',
        restorable: true,
      });
      runtime.emit({
        event: 'notice',
        data: {
          code: 'git_hook_quarantined',
          instance: null,
          params: {
            id,
            folder: repo,
            repo,
            path: `${repo}/.git/hooks`,
            hooks: 'pre-push',
            account: 'claude2',
          },
        },
      });
    },
    requestQuit() {
      host.simulateQuitRequest();
    },
    auth(scenario) {
      auth.scenario(scenario);
    },
    appUpdate(scenario) {
      updates.scenario(scenario);
    },
    chatsInProgress() {
      const count = tabChats.playInProgress();
      updates.scenario('ready');
      return count;
    },
    failNextRelaunch() {
      tabChats.failNextRelaunch();
    },
    resumedPast(reading) {
      tabChats.past.set(reading);
    },
    heavyTraffic(slot, isHeavy) {
      const entry = bySlot(slot);
      if (entry) traffic.setHeavy(entry.instance.id, isHeavy);
    },
    slowSetup(slot) {
      const entry = bySlot(slot);
      if (!entry) return;
      lifecycle.slowDownSetup(entry.instance.id);
      entry.provisioned = false;
      void lifecycle.restart(entry);
    },
    worktreeFolder(folder) {
      worktrees.setFolder(folder);
    },
    failNextWorktree() {
      worktrees.failNextStart();
    },
    worktreeWork(leavesWork) {
      worktrees.leavesWork = leavesWork;
    },
    failNextWorktreeRemoval() {
      worktrees.failNextRemoval();
    },
    failNextFileList() {
      chat.failNextFileList();
    },
    partialNextFileList() {
      chat.partialNextFileList();
    },
    dropFiles(kind) {
      host.simulateFileDrop([droppedAt(DROPS[kind])]);
    },
    fastMode(mode) {
      chat.set({ fastMode: mode });
    },
    outputStyles(list) {
      chat.set({ outputStyles: list });
    },
    billedByUsage(isOn) {
      chat.set({ isBilledByUsage: isOn });
    },
    chatSwitches() {
      return chat.current;
    },
    phoneRemote(scenario) {
      remote.scenario(scenario);
    },
    phoneScans() {
      remote.requestPairing();
    },
    secondPhoneScans() {
      remote.secondPhoneScans();
    },
    phoneWithdraws() {
      remote.phoneWithdraws();
    },
    phoneRequestTimesOut() {
      remote.requestTimesOut();
    },
    phoneConnects() {
      remote.phoneConnects();
    },
    newPhoneSignsIn() {
      remote.newPhoneSignsIn();
    },
    failPhoneSignOuts(fails) {
      remote.failSignOuts(fails);
    },
    presenceAnswers(answer) {
      remote.presenceAnswers(answer);
    },
    phoneAtTerminal(scenario) {
      phoneTerminals.play(scenario);
    },
    phoneTypes() {
      phoneTerminals.types();
    },
    grants(scenario) {
      grants.scenario(scenario);
    },
    grantStep(step) {
      grants.step(step);
    },
    grantEnds(reason) {
      grants.end(reason);
    },
    engines(slot, which) {
      engines.play(slot, which);
    },
    authorizationEnds(end) {
      engines.authorizationEnds(end);
    },
    claudeCodeOffers(models) {
      claudeModels.offer(models);
    },
    pageFromLinux(slot) {
      const entry = bySlot(slot);
      if (entry) runtime.pageFromLinux(entry.instance.id);
    },
    disks(scene) {
      disks.play(scene, lifecycle);
    },
    codex,
    quotas,
  };
}
