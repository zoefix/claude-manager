import type { Methods } from '../methods';
import {
  type BackupSummary,
  type DiskUsage,
  type Preferences,
  type PreferencesPatch,
  RESET_CONFIRMATION,
  type RestoreReport,
} from '../types';
import { disksOf } from './disks';
import { doctorChecks } from './doctor';
import type { Lifecycle } from './lifecycle';
import { defaultNotices, noticeHandlers } from './noticeSettings';
import type { MockRuntime } from './runtime';
import { defaultVoice, normalizeVoice } from './voiceSettings';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const THEME = /^[a-z0-9-]{1,40}$/;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
/** `MAX_CROSS_ACCOUNT_CONSENTS` in cm-model. */
const MAX_CONSENTS = 100;
/** `BackupPassword::MIN_CHARS` in cm-model. */
const MIN_BACKUP_PASSWORD = 12;

/** `Preferences::default()` in cm-model. */
function defaultPreferences(): Preferences {
  return {
    language: 'system',
    appearance: 'system',
    idleStopMinutes: 30,
    quitBehavior: 'ask',
    menuBar: true,
    hideIconInBackground: false,
    desktopIconAvatar: true,
    desktopIconAvatarHidden: [],
    terminal: { fontSize: 12, theme: 'system', screenReader: false },
    defaultResources: { cpus: 4, memoryMib: 4096, diskGib: 32 },
    shareWithMac: false,
    conversationSync: true,
    conversationSyncUpgraded: false,
    conversationSyncIntroduced: false,
    copyFromLinux: true,
    onboardingDone: false,
    wallpaper: { version: null, dim: 30, blur: 20, fit: 'fill' },
    shortcuts: null,
    phoneRemote: false,
    voice: defaultVoice(),
    notices: defaultNotices(),
    crossAccountConsents: [],
    newAccountDiskLocation: null,
  };
}

function isWhole(value: number, min: number, max: number): boolean {
  return Number.isInteger(value) && value >= min && value <= max;
}

function applyPreferences(runtime: MockRuntime, patch: PreferencesPatch): Preferences {
  const current = runtime.state.preferences;
  const next: Preferences = {
    language: patch.language ?? current.language,
    appearance: patch.appearance ?? current.appearance,
    idleStopMinutes: patch.idleStopMinutes ?? current.idleStopMinutes,
    quitBehavior: patch.quitBehavior ?? current.quitBehavior,
    menuBar: patch.menuBar ?? current.menuBar,
    hideIconInBackground: patch.hideIconInBackground ?? current.hideIconInBackground,
    desktopIconAvatar: patch.desktopIconAvatar ?? current.desktopIconAvatar,
    desktopIconAvatarHidden: patch.desktopIconAvatarHidden ?? current.desktopIconAvatarHidden,
    terminal: {
      fontSize: patch.terminal?.fontSize ?? current.terminal.fontSize,
      theme: patch.terminal?.theme ?? current.terminal.theme,
      screenReader: patch.terminal?.screenReader ?? current.terminal.screenReader,
    },
    defaultResources: {
      cpus: patch.defaultResources?.cpus ?? current.defaultResources.cpus,
      memoryMib: patch.defaultResources?.memoryMib ?? current.defaultResources.memoryMib,
      diskGib: patch.defaultResources?.diskGib ?? current.defaultResources.diskGib,
    },
    shareWithMac: patch.shareWithMac ?? current.shareWithMac,
    conversationSync: patch.conversationSync ?? current.conversationSync,
    conversationSyncUpgraded: current.conversationSyncUpgraded,
    conversationSyncIntroduced:
      patch.conversationSyncIntroduced ?? current.conversationSyncIntroduced,
    copyFromLinux: patch.copyFromLinux ?? current.copyFromLinux,
    onboardingDone: patch.onboardingDone ?? current.onboardingDone,
    // Only wallpaper.set and wallpaper.clear change its version.
    wallpaper: {
      version: current.wallpaper.version,
      dim: patch.wallpaper?.dim ?? current.wallpaper.dim,
      blur: patch.wallpaper?.blur ?? current.wallpaper.blur,
      fit: patch.wallpaper?.fit ?? current.wallpaper.fit,
    },
    // Only shortcuts.* change this.
    shortcuts: current.shortcuts,
    // Only remote.setEnabled changes this.
    phoneRemote: current.phoneRemote,
    // Replaced whole, tidied first as the daemon does.
    voice: patch.voice ? normalizeVoice(patch.voice) : current.voice,
    // Only deskNotice.setQuiet changes until when nothing pops up.
    notices: {
      isOn: patch.notices?.isOn ?? current.notices.isOn,
      needsYou: patch.notices?.needsYou ?? current.notices.needsYou,
      finished: patch.notices?.finished ?? current.notices.finished,
      failed: patch.notices?.failed ?? current.notices.failed,
      computer: patch.notices?.computer ?? current.notices.computer,
      plugins: patch.notices?.plugins ?? current.notices.plugins,
      showsContent: patch.notices?.showsContent ?? current.notices.showsContent,
      sound: patch.notices?.sound ?? current.notices.sound,
      quietUntil: current.notices.quietUntil,
    },
    // Only crossAccount.setConsent changes this.
    crossAccountConsents: current.crossAccountConsents,
    // A request of its own changes this.
    newAccountDiskLocation: current.newAccountDiskLocation,
  };
  // As the daemon: the menu bar icon is the way back while the Dock icon is hidden.
  if (patch.menuBar === false) next.hideIconInBackground = false;
  else if (patch.hideIconInBackground === true) next.menuBar = true;
  const invalid = (field: string) =>
    runtime.fail('invalid_request', `invalid value for preference ${field}`, { field });
  if (next.idleStopMinutes < 0 || next.idleStopMinutes > 1440) invalid('idleStopMinutes');
  if (next.terminal.fontSize < 8 || next.terminal.fontSize > 32) invalid('terminal.fontSize');
  if (next.desktopIconAvatarHidden.length > 1000) invalid('desktopIconAvatarHidden');
  if (!THEME.test(next.terminal.theme)) invalid('terminal.theme');
  if (!isWhole(next.wallpaper.dim, 0, 80)) invalid('wallpaper.dim');
  const { voice } = next;
  if (voice.glossary.length > 200) invalid('voice.glossary');
  if (voice.styles.length > 30) invalid('voice.styles');
  if (!(voice.llm.temperature >= 0 && voice.llm.temperature <= 2)) invalid('voice.llm.temperature');
  if (!isWhole(voice.llm.maxTokens, 1, 65_536)) invalid('voice.llm.maxTokens');
  if (!isWhole(voice.llm.timeoutSecs, 5, 300)) invalid('voice.llm.timeoutSecs');
  if (!isWhole(next.wallpaper.blur, 0, 40)) invalid('wallpaper.blur');
  if (!['fill', 'fit', 'center'].includes(next.wallpaper.fit)) invalid('wallpaper.fit');
  return next;
}

/** `removeChats` ends every chat host and forgets their records, as removing all data does. */
export function systemHandlers(
  runtime: MockRuntime,
  lifecycle: Lifecycle,
  removeChats: () => void = () => {},
) {
  const { state } = runtime;
  const disks = disksOf(runtime);

  const summary = (): BackupSummary => ({
    createdAt: runtime.timestamp(),
    appVersion: __APP_VERSION__,
    accounts: runtime.sortedInstances().map(({ instance }) => ({
      name: instance.name,
      slot: instance.slot,
      proxyName:
        state.proxies.find((entry) => entry.proxy.id === instance.proxyId)?.proxy.name ?? null,
      hasClaude: instance.hasClaude ?? true,
      hasCodex: instance.hasCodex ?? false,
    })),
    proxies: state.proxies.length,
    folders: state.folders.length,
    hasCredentials: state.proxies.some((entry) => entry.proxy.hasCredentials),
  });

  /** What restoring the summary's backup over the current settings reports. */
  const report = (): RestoreReport => ({
    accounts: runtime.sortedInstances().map(({ instance }) => ({
      id: instance.id,
      name: instance.name,
      slot: instance.slot,
      backupName: null,
      backupSlot: null,
      hasClaude: instance.hasClaude ?? true,
      hasCodex: instance.hasCodex ?? false,
      isNew: false,
    })),
    proxies: state.proxies.map(({ proxy }) => ({
      id: proxy.id,
      name: proxy.name,
      backupName: null,
      hasCredentials: proxy.hasCredentials,
      isNew: false,
    })),
    folders: state.folders.map(({ path, state: folderState }) => ({ path, state: folderState })),
  });

  const checkBackup = async (path: string, password: string) => {
    await runtime.sleep(900);
    if (password === 'wrong password') {
      runtime.fail('backup_wrong_password', 'wrong backup password');
    }
    if (path.endsWith('.corrupt')) runtime.fail('backup_corrupt', 'the backup is damaged');
  };

  /** Allocated bytes as the daemon measures them: clones count only their own blocks. */
  const diskUsage = (): DiskUsage => {
    const installed = (id: string) =>
      state.components.some(
        (component) => component.id === id && component.state.kind === 'installed',
      );
    return {
      linuxImages: installed('linux') ? 1_100_000_000 : 0,
      downloads: 318_000_000,
      logs: 42_000_000,
      trash: 0,
      conversations: 186_000_000,
      other: 12_400_000,
      accounts: runtime.sortedInstances().map(({ instance, status }) => ({
        instance: instance.id,
        // What is on a disk that can't be reached isn't counted.
        linux: status.diskMissing ? 0 : (state.diskUsage.get(instance.id)?.linux ?? 0),
      })),
      isPartial: disks.hasMissing(),
    };
  };

  /** Files the mock pretends already exist, so the replace confirmation can be tried. */
  const existingBackups = new Set<string>();

  const handlers: { [M in keyof Methods]?: Handler<M> } = {
    'system.status': () => runtime.systemStatus(),
    'system.snapshot': () => runtime.snapshot(),
    'system.shutdown': async ({ force }) => {
      const active = state.instances.filter((entry) =>
        ['starting', 'running', 'stopping'].includes(entry.status.state.kind),
      );
      const isBusy = active.length > 0 || disks.isMoving();
      if (isBusy && !force) runtime.fail('busy', 'accounts are running');
      runtime.emit({ event: 'daemon.stopping' });
      disks.interrupt();
      await Promise.all(active.map((entry) => lifecycle.stop(entry, true)));
      // The app starts a new background service right away, as cm-client does.
      runtime.schedule(50, () => runtime.setConnection('reconnecting'));
      runtime.schedule(1600, () => runtime.setConnection('connected'));
      return null;
    },
    'prefs.get': () => structuredClone(state.preferences),
    'prefs.update': (patch) => {
      state.preferences = applyPreferences(runtime, patch);
      runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
      return structuredClone(state.preferences);
    },
    ...noticeHandlers(runtime),
    // As the daemon: agreeing again keeps the first time, taking it back forgets it at once.
    'crossAccount.setConsent': ({ organization, agreed }) => {
      if (!UUID.test(organization)) {
        runtime.fail('invalid_request', 'invalid organization id', { field: 'organization' });
      }
      const id = organization.toLowerCase();
      const consents = state.preferences.crossAccountConsents;
      const isKnown = consents.some((consent) => consent.organization === id);
      if (agreed && !isKnown) {
        if (consents.length >= MAX_CONSENTS) {
          runtime.fail('invalid_request', 'too many cross-account consents', {
            field: 'crossAccountConsents',
          });
        }
        state.preferences = {
          ...state.preferences,
          crossAccountConsents: [...consents, { organization: id, agreedAt: runtime.timestamp() }],
        };
      } else if (!agreed) {
        state.preferences = {
          ...state.preferences,
          crossAccountConsents: consents.filter((consent) => consent.organization !== id),
        };
      }
      runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
      return structuredClone(state.preferences);
    },
    'backup.create': async ({ path, password, overwrite = false }) => {
      if ([...password].length < MIN_BACKUP_PASSWORD) {
        runtime.fail('backup_password_too_short', 'the backup password is too short', {
          min: String(MIN_BACKUP_PASSWORD),
        });
      }
      if (existingBackups.has(path) && !overwrite) {
        runtime.fail('backup_file_exists', `${path} already exists`, { path });
      }
      await runtime.sleep(1100);
      existingBackups.add(path);
      return { path, summary: summary() };
    },
    'backup.inspect': async ({ path, password }) => {
      await checkBackup(path, password);
      return summary();
    },
    'backup.restore': async ({ path, password }) => {
      await checkBackup(path, password);
      const isBusy =
        state.sessions.length > 0 ||
        state.instances.some(
          (entry) => entry.status.state.kind !== 'stopped' && entry.status.state.kind !== 'failed',
        );
      if (isBusy) runtime.fail('busy', 'accounts are running');
      await runtime.sleep(700);
      runtime.sendSnapshot();
      return report();
    },
    'guard.list': () => structuredClone(state.guard),
    'guard.restore': ({ id }) => {
      const item =
        state.guard.find((candidate) => candidate.id === id) ??
        runtime.fail('not_found', `guard item ${id}`, { reference: id });
      if (!item.restorable) {
        runtime.fail('guard_not_restorable', `item ${id} cannot be put back`, {
          id,
          state: item.state,
        });
      }
      Object.assign(item, { state: 'restored', restorable: false });
      return structuredClone(item);
    },
    'system.doctor': async () => {
      await runtime.sleep(1600);
      return doctorChecks(runtime);
    },
    'system.diskUsage': async () => {
      await runtime.sleep(700);
      return diskUsage();
    },
    'system.reset': async ({ confirm }) => {
      if (confirm !== RESET_CONFIRMATION) {
        runtime.fail('confirmation_mismatch', 'confirmation mismatch', {
          expected: RESET_CONFIRMATION,
        });
      }
      if (state.instances.some((entry) => entry.status.state.kind === 'deleting')) {
        runtime.fail('busy', 'an account is being deleted');
      }
      disks.refuseWhileMoving();
      await Promise.all(state.instances.map((entry) => lifecycle.stop(entry, true)));
      await runtime.sleep(800);
      // Item by item, as the daemon reports it. Downloads, the terminal commands and the
      // next account number stay; the pooled conversations go with the accounts, and so do the
      // chats the service held.
      removeChats();
      for (const entry of state.instances.splice(0)) {
        runtime.emit({ event: 'instance.removed', data: { id: entry.instance.id } });
      }
      for (const entry of state.proxies.splice(0)) {
        runtime.emit({ event: 'proxy.removed', data: { id: entry.proxy.id } });
      }
      for (const folder of state.folders.splice(0)) {
        runtime.emit({ event: 'folder.removed', data: { id: folder.id } });
      }
      state.workspaces.clear();
      state.sessions = [];
      state.diskUsage.clear();
      state.wallpaper = null;
      state.preferences = { ...defaultPreferences(), shortcuts: state.preferences.shortcuts };
      runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
      disks.reset();
      return null;
    },
  };

  return handlers;
}
