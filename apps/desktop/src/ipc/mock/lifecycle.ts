import { apiError } from '../errors';
import type { ApiError, BootPhase, InstanceStatus, SessionInfo } from '../types';
import { claudeCodeAtStart, installedClaudeCode, missingClaudeVersion } from './claudeVersion';
import type { MockInstance } from './fixtures';
import { reportProxyHealth } from './proxyChecks';
import { regionGate } from './region';
import type { MockRuntime } from './runtime';
import { MockSetup } from './setup';
import type { MockTraffic } from './traffic';

const PHASE_MILLISECONDS: Record<BootPhase, number> = {
  waitingForDownload: 600,
  checkingProxy: 1600,
  preparingDisk: 900,
  firstTimeSetup: 1500,
  startingLinux: 1400,
  tidyingFirmware: 4000,
  waitingForLinux: 2200,
  connectingFolders: 700,
  ready: 300,
};

interface Boot {
  cancelled: boolean;
  waiters: ((status: InstanceStatus) => void)[];
}

type SessionEndListener = (session: SessionInfo, reason: 'instanceStopping') => void;

/** What stopping leaves of an account's status. */
const AT_REST: Partial<InstanceStatus> = {
  state: { kind: 'stopped' },
  sessions: 0,
  pendingRestart: false,
  proxyHealth: undefined,
  setup: undefined,
  claudeCode: undefined,
};

/** All it needs is in the account's Linux. */
const isProvisioned = ({ instance, provisioned, withoutClaude }: MockInstance) =>
  provisioned && (instance.hasClaude === false || !withoutClaude);

/** Simulates starting and stopping accounts, one boot at a time per account. */
export class Lifecycle {
  private readonly boots = new Map<string, Boot>();
  private readonly failNext = new Map<string, ApiError>();
  private readonly sessionEndListeners = new Set<SessionEndListener>();
  private readonly setup: MockSetup;

  constructor(
    private readonly runtime: MockRuntime,
    traffic: MockTraffic,
  ) {
    this.setup = new MockSetup(runtime, traffic);
  }

  /** Why an account can't start right now; set by the mock's auth, copy and disk rules. */
  startGuard: ((entry: MockInstance) => ApiError | null) | null = null;

  /** Makes the next boot of an account fail while checking its proxy. */
  failNextBoot(instanceId: string, error: ApiError): void {
    this.failNext.set(instanceId, error);
  }

  /** Makes the account's first-time setup download slowly, until one finishes. */
  slowDownSetup(instanceId: string): void {
    this.setup.slowDown(instanceId);
  }

  onSessionEnd(listener: SessionEndListener): () => void {
    this.sessionEndListeners.add(listener);
    return () => this.sessionEndListeners.delete(listener);
  }

  isBooting(instanceId: string): boolean {
    return this.boots.has(instanceId);
  }

  /** Starts an account, or joins the boot already in progress. Resolves when it settles. */
  start(entry: MockInstance, resumeFrom?: BootPhase): Promise<InstanceStatus> {
    const kind = entry.status.state.kind;
    // A sandbox on its way to another disk stays off until it is there.
    if (kind === 'running' || kind === 'moving') {
      return Promise.resolve(structuredClone(entry.status));
    }
    const existing = this.boots.get(entry.instance.id);
    if (existing) return new Promise((resolve) => existing.waiters.push(resolve));
    const boot: Boot = { cancelled: false, waiters: [] };
    this.boots.set(entry.instance.id, boot);
    const settled = new Promise<InstanceStatus>((resolve) => boot.waiters.push(resolve));
    void this.run(entry, boot, resumeFrom);
    return settled;
  }

  private phases(entry: MockInstance): BootPhase[] {
    const state = this.runtime.state;
    const linux = state.components.find((component) => component.id === 'linux');
    const phases: BootPhase[] = [];
    if (linux?.state.kind !== 'installed') {
      // The time zone comes before everything else, even the download.
      if (!entry.instance.isTimezoneSettled) phases.push('checkingProxy');
      phases.push('waitingForDownload');
    }
    phases.push('checkingProxy', 'preparingDisk', 'startingLinux', 'waitingForLinux');
    if (!entry.firstBootDone) phases.push('firstTimeSetup');
    phases.push('connectingFolders', 'ready');
    return phases;
  }

  private async run(entry: MockInstance, boot: Boot, resumeFrom?: BootPhase): Promise<void> {
    const { runtime } = this;
    let phases = this.phases(entry);
    if (resumeFrom) phases = phases.slice(Math.max(0, phases.indexOf(resumeFrom)));
    if (entry.status.state.kind !== 'starting') {
      runtime.setStatus(entry, {
        state: { kind: 'starting', phase: phases[0] ?? 'ready' },
        lastError: null,
      });
    }
    for (const phase of phases) {
      if (boot.cancelled) return;
      runtime.setStatus(entry, { state: { kind: 'starting', phase } });
      const failure = await this.runPhase(entry, phase, boot);
      if (boot.cancelled) return;
      if (failure) {
        this.finish(entry, boot, { state: { kind: 'failed', error: failure }, lastError: failure });
        return;
      }
    }
    // A pinned version with no release behind it fails to install, and retrying won't help.
    const missing = missingClaudeVersion(entry);
    const claudeCode = claudeCodeAtStart(entry);
    const isSetUp = isProvisioned(entry);
    this.finish(entry, boot, {
      state: { kind: 'running' },
      pendingRestart: false,
      setup: missing
        ? { kind: 'failed', error: missing }
        : isSetUp
          ? { kind: 'done' }
          : { kind: 'pending' },
      claudeCode: claudeCode && isSetUp && !missing ? installedClaudeCode(claudeCode) : claudeCode,
    });
    reportProxyHealth(runtime, entry);
    if (!isSetUp && !missing) void this.setup.run(entry);
  }

  /** Installs what an account lacks now that it runs; one that is off does so when it starts. */
  setUp(entry: MockInstance): void {
    if (entry.status.state.kind !== 'running') return;
    const missing = missingClaudeVersion(entry);
    if (missing) {
      this.runtime.setStatus(entry, { setup: { kind: 'failed', error: missing } });
      return;
    }
    this.runtime.setStatus(entry, { claudeCode: claudeCodeAtStart(entry) });
    void this.setup.run(entry);
  }

  private async runPhase(
    entry: MockInstance,
    phase: BootPhase,
    boot: Boot,
  ): Promise<ApiError | null> {
    const { runtime } = this;
    const id = entry.instance.id;
    switch (phase) {
      case 'waitingForDownload': {
        const linux = () => runtime.state.components.find((component) => component.id === 'linux');
        while (!boot.cancelled && linux()?.state.kind !== 'installed') {
          await runtime.sleep(PHASE_MILLISECONDS.waitingForDownload);
        }
        return null;
      }
      case 'checkingProxy': {
        await runtime.sleep(PHASE_MILLISECONDS.checkingProxy);
        const planned = this.failNext.get(id);
        if (planned) {
          this.failNext.delete(id);
          await runtime.sleep(1400);
          return planned;
        }
        const proxyId = entry.instance.proxyId;
        if (!proxyId) {
          return apiError('proxy_not_set', 'the account has no proxy', {
            account: entry.instance.name,
          });
        }
        return regionGate(runtime, entry, proxyId);
      }
      case 'connectingFolders':
        await runtime.sleep(PHASE_MILLISECONDS.connectingFolders);
        if (!boot.cancelled) entry.firstBootDone = true;
        return null;
      default:
        await runtime.sleep(PHASE_MILLISECONDS[phase]);
        return null;
    }
  }

  private finish(entry: MockInstance, boot: Boot, patch: Partial<InstanceStatus>): void {
    this.boots.delete(entry.instance.id);
    this.runtime.setStatus(entry, patch);
    for (const resolve of boot.waiters) resolve(structuredClone(entry.status));
  }

  /** Calls off whatever the account was starting with. */
  private abandonBoot(entry: MockInstance): void {
    const id = entry.instance.id;
    this.setup.cancel(id);
    const boot = this.boots.get(id);
    if (!boot) return;
    boot.cancelled = true;
    this.boots.delete(id);
    for (const resolve of boot.waiters) resolve(structuredClone(entry.status));
  }

  /** Stops an account at once, whatever it was doing: only the scenarios do. */
  rest(entry: MockInstance): void {
    this.abandonBoot(entry);
    this.endSessions(entry.instance.id);
    this.runtime.setStatus(entry, AT_REST);
  }

  async stop(entry: MockInstance, force: boolean): Promise<InstanceStatus> {
    const { runtime } = this;
    const id = entry.instance.id;
    this.abandonBoot(entry);
    const kind = entry.status.state.kind;
    if (kind === 'stopped' || kind === 'moving' || kind === 'deleting') {
      return structuredClone(entry.status);
    }
    if (kind === 'failed') {
      runtime.setStatus(entry, { state: { kind: 'stopped' } });
      return structuredClone(entry.status);
    }
    runtime.setStatus(entry, { state: { kind: 'stopping' } });
    this.endSessions(id);
    await runtime.sleep(force ? 250 : 1200);
    runtime.setStatus(entry, AT_REST);
    return structuredClone(entry.status);
  }

  async restart(entry: MockInstance): Promise<InstanceStatus> {
    await this.stop(entry, false);
    return this.start(entry);
  }

  private endSessions(instanceId: string): void {
    const { runtime } = this;
    const ending = runtime.state.sessions.filter((session) => session.instance === instanceId);
    runtime.state.sessions = runtime.state.sessions.filter(
      (session) => session.instance !== instanceId,
    );
    for (const session of ending) {
      for (const listener of this.sessionEndListeners) listener(session, 'instanceStopping');
      runtime.emit({
        event: 'session.closed',
        data: { instance: instanceId, session: session.id },
      });
    }
  }
}
