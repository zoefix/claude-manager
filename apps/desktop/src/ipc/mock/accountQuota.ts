// What an account has used of its quotas in the preview (`instance.quota`): its Claude's as 協作
// shows it, and its Codex's by a name for `?codexQuota=` and tests, read again when it is asked.
import type {
  CodexQuota,
  InstanceId,
  InstanceQuota,
  InstanceTarget,
  TeamQuotaReading,
  TeamQuotaWindow,
} from '../types';
import { sampleWindows } from './crew/quotaSamples';
import type { MockInstance } from './fixtures';
import type { MockRuntime } from './runtime';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export const MOCK_CODEX_QUOTAS = [
  /** Five hours and a week, with room in both. */
  'plus',
  /** A week alone, as the larger plans have. */
  'pro',
  /** The five hours are used up. */
  'full',
  /** What the company or the workspace allows is used up. */
  'workspace',
  /** Thirty days, as without a plan. */
  'free',
  /** It says nothing of any window. */
  'none',
] as const;
export type MockCodexQuota = (typeof MOCK_CODEX_QUOTAS)[number];

/** `usedPercent` of the window of `minutes`, which starts afresh so long from now. */
type Sample = [minutes: number, usedPercent: number, resetsIn: number];

const FIVE_HOURS = 300;
const WEEK = 10_080;
const SAMPLES: Record<MockCodexQuota, readonly Sample[]> = {
  plus: [
    [FIVE_HOURS, 23, 3 * HOUR + 12 * MINUTE],
    [WEEK, 41, 2 * DAY + 5 * HOUR],
  ],
  pro: [[WEEK, 64, 5 * DAY + 2 * HOUR]],
  full: [
    [FIVE_HOURS, 100, 48 * MINUTE],
    [WEEK, 72, 2 * DAY + 5 * HOUR],
  ],
  workspace: [[WEEK, 38, 4 * DAY]],
  free: [[43_200, 86, 17 * DAY]],
  none: [],
};

function codexQuota(which: MockCodexQuota, now: number, readAt: number): CodexQuota {
  const windows = SAMPLES[which].map(([minutes, percent, resetsIn]) => ({
    kind: minutes === FIVE_HOURS ? 'fiveHour' : minutes === WEEK ? 'weekly' : 'other',
    percent,
    minutes,
    resetsAt: new Date(now + resetsIn).toISOString(),
  })) satisfies CodexQuota['windows'];
  const isWorkspaceLimit = which === 'workspace';
  return {
    windows,
    isReached: isWorkspaceLimit || windows.some(({ percent }) => percent >= 100),
    ...(isWorkspaceLimit ? { isWorkspaceLimit } : {}),
    readAt: new Date(readAt).toISOString(),
  };
}

/** As the daemon has it: the window of all models, until it starts afresh. */
function claudeWindow(
  readings: readonly TeamQuotaReading[],
  window: TeamQuotaWindow,
): InstanceQuota['weekly'] {
  const read = readings.find((each) => each.window === window && each.name === undefined);
  return read ? { percent: read.usedPercent ?? 0, resetsAt: read.resetsAt ?? null } : null;
}

export class MockQuotas {
  private which: MockCodexQuota = 'plus';
  /** When each account's Codex was read, where that is not a moment ago. */
  private readonly readAt = new Map<InstanceId, number>();
  /** How long ago every other was. */
  private readAgo = 4 * MINUTE;

  constructor(private readonly runtime: MockRuntime) {
    if (!import.meta.env.DEV || typeof window === 'undefined') return;
    // `?codexQuota=full` has the five hours of Codex used up, `?codexQuotaAge=20` (hours) reads
    // it that long ago.
    const url = new URLSearchParams(window.location.search);
    this.which = MOCK_CODEX_QUOTAS.find((each) => each === url.get('codexQuota')) ?? this.which;
    this.readAgo = Number(url.get('codexQuotaAge') ?? 0) * HOUR || this.readAgo;
  }

  handlers() {
    return {
      'instance.quota': ({ instance }: InstanceTarget): InstanceQuota =>
        this.quotaOf(this.runtime.findInstance(instance)),
    };
  }

  /** Somebody asked the account's Codex. */
  readAnew(instance: InstanceId): void {
    this.readAt.set(instance, this.runtime.now());
  }

  // ── Controls for development and tests ──

  /** What Codex says of its quota from now on, last read `readAgo` milliseconds ago. */
  codex(which: MockCodexQuota, readAgo = this.readAgo): void {
    this.which = which;
    this.readAgo = readAgo;
    this.readAt.clear();
  }

  private quotaOf({ instance, status }: MockInstance): InstanceQuota {
    const now = this.runtime.now();
    const claude =
      instance.hasClaude === false ? [] : (sampleWindows(`account:${instance.id}`, now) ?? []);
    const signIn = status.codex?.signIn;
    const isOnPlan = signIn?.kind === 'signedIn' && !signIn.isKey;
    const readAt = this.readAt.get(instance.id) ?? now - this.readAgo;
    return {
      fiveHour: claudeWindow(claude, 'five_hour'),
      weekly: claudeWindow(claude, 'weekly'),
      readAt: claude[0]?.observedAt ?? null,
      ...(instance.hasCodex && isOnPlan ? { codex: codexQuota(this.which, now, readAt) } : {}),
    };
  }
}
