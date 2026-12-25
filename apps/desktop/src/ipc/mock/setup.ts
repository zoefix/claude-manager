import type { InstanceId, SetupProgress, SetupStep } from '../types';
import { installedClaudeCode } from './claudeVersion';
import type { MockInstance } from './fixtures';
import type { MockRuntime } from './runtime';
import type { MockTraffic } from './traffic';

const KB = 1000;
const MB = 1000 * KB;

/** Claude Code's download (claude.zst), as its release manifest gives the size. */
export const CLAUDE_CODE_BYTES = 102_117_787;
/** What apt fetches when the packages that ship with the app cannot be used. */
export const APT_DOWNLOAD_BYTES = 19_412_336;

const SETUP_STEPS: readonly SetupStep[] = ['system', 'packages', 'claudeCode'];

/** What the account's Linux still lacks. */
function stepsOf({ instance, provisioned }: MockInstance): readonly SetupStep[] {
  if (instance.hasClaude === false) return ['system', 'packages'];
  return provisioned ? ['claudeCode'] : SETUP_STEPS;
}

/** Bytes a second during the given second of a leg, counted from 0. */
type Rate = (second: number) => number;

/** One stretch of a step, as Linux's network shows it. */
type Leg =
  /** Work that downloads nothing, such as installing the bundled packages. */
  | { kind: 'quiet'; milliseconds: number }
  /** A download of unknown size, such as `apt-get update` or the installer's manifest. */
  | { kind: 'fetch'; seconds: number; rate: Rate }
  /** A download of known size; with `seconds`, it stalls that far in. */
  | { kind: 'download'; size: number; rate: Rate; seconds?: number }
  /** Waiting after a stall; the legs after it are the next try. */
  | { kind: 'retry'; seconds: number }
  /** Unpacking what came in: the download is complete and the network goes quiet. */
  | { kind: 'unpack'; seconds: number };

type Plan = Record<SetupStep, readonly Leg[]>;

/** A speed that wanders between `low` and `high`, the way a real connection does. */
function wander(low: number, high: number, phase = 0): Rate {
  return (second) => {
    const wave =
      0.5 + 0.32 * Math.sin(second * 0.9 + phase) + 0.18 * Math.sin(second * 2.3 + phase * 2);
    return Math.round(low + (high - low) * wave);
  };
}

/** Exactly these speeds, one a second, holding the last. */
function speeds(list: readonly number[]): Rate {
  return (second) => list[Math.min(second, list.length - 1)] ?? 0;
}

/** The usual first setup: the bundled packages, then Claude Code, whose first try stalls. */
const USUAL: Plan = {
  system: [{ kind: 'quiet', milliseconds: 600 }],
  packages: [{ kind: 'quiet', milliseconds: 2500 }],
  claudeCode: [
    { kind: 'fetch', seconds: 1, rate: speeds([46 * KB]) },
    {
      kind: 'download',
      size: CLAUDE_CODE_BYTES,
      rate: speeds([2.4 * MB, 3.9 * MB, 3.6 * MB, 1.1 * MB]),
      seconds: 4,
    },
    { kind: 'retry', seconds: 4 },
    { kind: 'fetch', seconds: 1, rate: speeds([52 * KB]) },
    { kind: 'download', size: CLAUDE_CODE_BYTES, rate: wander(8.2 * MB, 9.9 * MB) },
    { kind: 'unpack', seconds: 2 },
  ],
};

/** A slow connection: apt fetches the packages over the network, then Claude Code crawls in. */
const SLOW: Plan = {
  system: [{ kind: 'quiet', milliseconds: 600 }],
  packages: [
    { kind: 'fetch', seconds: 20, rate: wander(12 * KB, 40 * KB) },
    { kind: 'download', size: APT_DOWNLOAD_BYTES, rate: wander(150 * KB, 480 * KB, 1) },
    { kind: 'unpack', seconds: 4 },
  ],
  claudeCode: [
    { kind: 'fetch', seconds: 2, rate: wander(18 * KB, 34 * KB, 2) },
    { kind: 'download', size: CLAUDE_CODE_BYTES, rate: wander(0.3 * MB, 1.1 * MB, 3) },
    { kind: 'unpack', seconds: 3 },
  ],
};

/** A step's download as the daemon counts it: per try, averaged over the last five seconds. */
class Attempt {
  number = 1;
  private bytes = 0;
  private recent: number[] = [];
  private size: { done: number; total: number } | null = null;

  /** One second in which `bytes` arrived, `forFile` of them into the download of known size. */
  add(bytes: number, forFile = 0): void {
    this.bytes += bytes;
    this.recent = [...this.recent.slice(-4), bytes];
    if (this.size) this.size.done = Math.min(this.size.total, this.size.done + forFile);
  }

  startFile(total: number): void {
    this.size = { done: 0, total };
  }

  remaining(): number {
    return this.size ? this.size.total - this.size.done : 0;
  }

  retry(): void {
    this.number += 1;
    this.bytes = 0;
    this.recent = [];
    this.size = null;
  }

  progress(retryInSeconds?: number): SetupProgress {
    const average = this.recent.reduce((sum, bytes) => sum + bytes, 0) / (this.recent.length || 1);
    return {
      attempt: this.number,
      bytes: this.bytes,
      bytesPerSecond: retryInSeconds === undefined ? Math.round(average) : 0,
      ...(retryInSeconds === undefined ? {} : { retryInSeconds }),
      ...(this.size ? { done: this.size.done, total: this.size.total } : {}),
    };
  }
}

/**
 * What is installed the first time inside a running account, step by step, the way the daemon
 * reports it; the account's traffic follows the downloads.
 */
export class MockSetup {
  private readonly runs = new Map<InstanceId, { cancelled: boolean }>();
  private readonly slow = new Set<InstanceId>();

  constructor(
    private readonly runtime: MockRuntime,
    private readonly traffic: MockTraffic,
  ) {}

  /** The account's setups download slowly until one of them finishes. */
  slowDown(instance: InstanceId): void {
    this.slow.add(instance);
  }

  cancel(instance: InstanceId): void {
    const run = this.runs.get(instance);
    if (!run) return;
    run.cancelled = true;
    this.runs.delete(instance);
    this.traffic.setDownload(instance, null);
  }

  async run(entry: MockInstance): Promise<void> {
    const id = entry.instance.id;
    this.cancel(id);
    const run = { cancelled: false };
    this.runs.set(id, run);
    const plan = this.slow.has(id) ? SLOW : USUAL;
    for (const step of stepsOf(entry)) {
      if (!(await this.runStep(entry, run, step, plan[step]))) return;
    }
    this.runs.delete(id);
    this.slow.delete(id);
    this.traffic.setDownload(id, null);
    entry.provisioned = true;
    if (entry.instance.hasClaude === false) {
      entry.withoutClaude ??= {};
      this.runtime.setStatus(entry, { setup: { kind: 'done' } });
      return;
    }
    const signIns = entry.withoutClaude;
    entry.withoutClaude = undefined;
    this.runtime.setStatus(entry, {
      setup: { kind: 'done' },
      claudeCode: installedClaudeCode(entry.status.claudeCode),
      ...signIns,
    });
  }

  /** Whether the step got through all its legs before the setup was cancelled. */
  private async runStep(
    entry: MockInstance,
    run: { cancelled: boolean },
    step: SetupStep,
    legs: readonly Leg[],
  ): Promise<boolean> {
    const { runtime, traffic } = this;
    const id = entry.instance.id;
    const attempt = new Attempt();
    const report = (progress?: SetupProgress) =>
      runtime.setStatus(entry, {
        setup: progress ? { kind: 'running', step, progress } : { kind: 'running', step },
      });
    /** One second at `bytes` a second; false once the setup was cancelled meanwhile. */
    const second = async (bytes: number) => {
      traffic.setDownload(id, bytes);
      await runtime.sleep(1000);
      return !run.cancelled;
    };

    report();
    for (const leg of legs) {
      switch (leg.kind) {
        case 'quiet':
          traffic.setDownload(id, 0);
          await runtime.sleep(leg.milliseconds);
          if (run.cancelled) return false;
          break;
        case 'fetch':
          for (let index = 0; index < leg.seconds; index += 1) {
            const bytes = leg.rate(index);
            if (!(await second(bytes))) return false;
            attempt.add(bytes);
            report(attempt.progress());
          }
          break;
        case 'download':
          attempt.startFile(leg.size);
          for (let index = 0; attempt.remaining() > 0; index += 1) {
            if (leg.seconds !== undefined && index >= leg.seconds) break;
            const bytes = Math.min(leg.rate(index), attempt.remaining());
            if (!(await second(bytes))) return false;
            attempt.add(bytes, bytes);
            report(attempt.progress());
          }
          break;
        case 'retry':
          for (let left = leg.seconds; left > 0; left -= 1) {
            report(attempt.progress(left));
            if (!(await second(0))) return false;
          }
          attempt.retry();
          report(attempt.progress());
          break;
        case 'unpack':
          for (let index = 0; index < leg.seconds; index += 1) {
            if (!(await second(0))) return false;
            attempt.add(0);
            report(attempt.progress());
          }
          break;
      }
    }
    return !run.cancelled;
  }
}
