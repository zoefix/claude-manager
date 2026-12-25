// The accounts' Claude in the preview as one of their providers: given to an account that has none,
// and taken out of it again.
import type { InstanceStatus } from '../types';
import type { MockInstance } from './fixtures';
import type { MockRuntime } from './runtime';

/** All the status says of Claude, with nobody signed in to it. */
const NOBODY = {
  signedInAs: null,
  signedInFromDesktop: undefined,
  signInEnded: undefined,
  engines: undefined,
  monitored: undefined,
  desktopMonitored: undefined,
  receiverPlugins: undefined,
  renewal: undefined,
} satisfies Partial<InstanceStatus>;

export class MockClaudeProvider {
  constructor(
    private readonly runtime: MockRuntime,
    /** Installs what a running account still lacks. */
    private readonly setUp: (entry: MockInstance) => void,
  ) {}

  /** Its Linux installs it now, or when it starts next; what had failed is tried once more. */
  add(entry: MockInstance): void {
    const isNew = entry.instance.hasClaude === false;
    if (!isNew && entry.status.setup?.kind !== 'failed') return;
    if (isNew) this.has(entry, true);
    this.setUp(entry);
  }

  remove(entry: MockInstance, deletesRecords: boolean): void {
    if (entry.instance.hasClaude === false) return;
    const { status } = entry;
    const keys = Object.keys(NOBODY) as (keyof typeof NOBODY)[];
    const signIns = Object.fromEntries(keys.map((key) => [key, status[key]]));
    entry.withoutClaude = deletesRecords ? {} : signIns;
    this.has(entry, false);
  }

  /** Whether the account has it, which says nothing of who is signed in to it either way. */
  private has(entry: MockInstance, hasClaude: boolean): void {
    entry.instance = { ...entry.instance, hasClaude, hasCodex: entry.instance.hasCodex ?? false };
    this.runtime.instanceChanged(entry);
    this.runtime.setStatus(entry, { ...NOBODY, claudeCode: undefined });
  }
}
