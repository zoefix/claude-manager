import { vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { codexCase, type MockCodexCase } from '@/ipc/mock/codex/cases';
import { createInitialState, ids } from '@/ipc/mock/fixtures';
import type { InstanceView, ShortcutStatus, Snapshot } from '@/ipc/types';

export { ids };

/** The mock's starting data as a snapshot, for tests that need realistic entities. */
export function sampleSnapshot(): Snapshot {
  const state = createInitialState(Date.parse('2026-10-14T10:00:00Z'));
  return {
    system: {
      daemonVersion: '0.1.0',
      protocol: 4,
      pid: 4242,
      profile: 'dev',
      runtime: 'fake',
      startedAt: state.startedAt,
      recoveredFromCrash: false,
      instances: state.instances.length,
      running: 2,
      sessions: state.sessions.length,
      dataDir: '/tmp/cm',
      logDir: '/tmp/cm/logs',
    },
    // Like the daemon, the two flags go out only when true.
    instances: state.instances.map(({ instance, status, proxyHidden, managed }) => ({
      instance,
      status,
      ...(proxyHidden ? { proxyHidden } : {}),
      ...(managed ? { managed } : {}),
    })),
    proxies: state.proxies.map((entry) => entry.proxy),
    folders: state.folders,
    preferences: state.preferences,
    components: state.components,
    logins: state.logins,
    browsers: [],
    authorizations: [],
    engineOffers: [],
    desktopWanted: [],
    guestBrowser: true,
  };
}

export function sampleInstance(name: 'work' | 'personal' | 'clientA' | 'research'): InstanceView {
  const view = sampleSnapshot().instances.find((candidate) => candidate.instance.id === ids[name]);
  if (!view) throw new Error(`no sample account ${name}`);
  return view;
}

/** The account with Codex alone, of whose Claude there is nothing to tell. */
export function codexAlone(view: InstanceView, which: MockCodexCase = 'signedIn'): InstanceView {
  return {
    ...view,
    instance: { ...view.instance, hasClaude: false, hasCodex: true },
    status: {
      ...view.status,
      signedInAs: null,
      signedInFromDesktop: undefined,
      signInEnded: undefined,
      engines: undefined,
      claudeCode: undefined,
      monitored: undefined,
      codex: codexCase(which, view.status.since) ?? undefined,
    },
  };
}

/** The account with Codex beside its Claude. */
export function codexBeside(view: InstanceView, which: MockCodexCase = 'signedIn'): InstanceView {
  return {
    ...view,
    instance: { ...view.instance, hasClaude: true, hasCodex: true },
    status: { ...view.status, codex: codexCase(which, view.status.since) ?? undefined },
  };
}

const USER_AGENTS = {
  mac: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)',
  windows:
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0',
};

/** Makes the webview's user agent read like `platform` until the test ends. */
export function pretendPlatform(platform: keyof typeof USER_AGENTS): void {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(USER_AGENTS[platform]);
}

/** What the Windows shell does when the window leaves the screen or comes back (page_sight.rs). */
export function pretendWindowShown(isShown: boolean): void {
  window.__cmWindowShown = isShown;
  window.dispatchEvent(new Event('cm-window-shown'));
}

/**
 * Answers `shortcuts.*` with `before`, and with `after` once "Add to PATH" was requested.
 * With `before` null, the status never arrives, as while the daemon is still checking.
 */
export function stubShortcuts(
  connection: MockConnection,
  before: ShortcutStatus | null,
  after: ShortcutStatus | null = before,
): void {
  let current = before;
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    if (method === 'shortcuts.status') {
      return current ? structuredClone(current) : new Promise<never>(() => {});
    }
    if (method === 'shortcuts.install') {
      if ((params as { addToPath: boolean }).addToPath) current = after;
      return structuredClone(current);
    }
    return call(method as never, params as never);
  }) as typeof connection.client.call;
}
