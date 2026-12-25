import { apiError, DaemonError } from '../errors';
import type { MethodName } from '../methods';
import type {
  AccountArchiveCreated,
  AccountArchiveImported,
  AccountArchiveSummary,
  ArchiveOperationTarget,
  ArchiveStage,
  CreateAccountArchive,
  OpenAccountArchive,
} from '../types';
import { copyRestricted, isExportRestricted, type MockSeatArchive } from './copyRestriction';
import { fromUrl } from './fromUrl';
import type { MockRuntime } from './runtime';

/**
 * What of its Codex keeps an account from being exported just so: `worktrees` that would stay
 * behind, until the person agrees, or a sign-in in its Linux's `keyring`.
 */
export const MOCK_CODEX_STAYS = ['worktrees', 'keyring'] as const;
export type MockCodexStays = (typeof MOCK_CODEX_STAYS)[number];

const GB = 1024 ** 3;
/** The daemon reports at most four times a second. */
const TICK = 250;

interface Step {
  stage: ArchiveStage;
  /** Bytes of the stage; 0 for a stage without a size. */
  total: number;
  /** How long the stage takes, live. */
  seconds: number;
}

const EXPORT: Step[] = [
  { stage: 'preparing', total: 0, seconds: 2 },
  { stage: 'linuxCopy', total: 11.6 * GB, seconds: 30 },
  { stage: 'linuxCheck', total: 12.4 * GB, seconds: 24 },
  { stage: 'scanning', total: 32 * GB, seconds: 4 },
  { stage: 'writing', total: 11.8 * GB, seconds: 20 },
  { stage: 'verifying', total: 11.9 * GB, seconds: 5 },
];

const INSPECT: Step[] = [{ stage: 'reading', total: 11.8 * GB, seconds: 9 }];

const IMPORT: Step[] = [
  { stage: 'extracting', total: 11.8 * GB, seconds: 14 },
  { stage: 'finishing', total: 0, seconds: 1 },
];

/**
 * Account copies as the daemon makes them, stage by stage with `account.archive.progress`,
 * without writing anything. Without background activity (tests), every stage ends at once.
 */
export class MockArchives {
  private running: { operation: string; cancel: () => void } | null = null;
  /** Where files picked from now on are refused for holding a company seat. */
  seatArchive: MockSeatArchive = null;
  /** `?codexStays=worktrees` in the preview. */
  codexStays: MockCodexStays | null;

  constructor(private readonly runtime: MockRuntime) {
    this.codexStays = fromUrl('codexStays', MOCK_CODEX_STAYS);
  }

  handlers(): Partial<Record<MethodName, (params: never) => unknown>> {
    return {
      'account.archive.create': (params: CreateAccountArchive) => this.create(params),
      'account.archive.inspect': (params: OpenAccountArchive) => this.inspect(params),
      'account.archive.import': (params: OpenAccountArchive) => this.restore(params),
      'account.archive.cancel': ({ operation }: ArchiveOperationTarget) => {
        if (this.running?.operation === operation) this.running.cancel();
        return null;
      },
    };
  }

  private async create(params: CreateAccountArchive): Promise<AccountArchiveCreated> {
    const entry = this.runtime.findInstance(params.instanceId);
    const refusal = () => {
      if (!isExportRestricted(entry.status)) return;
      throw new DaemonError(copyRestricted('the account is signed in to a company seat'));
    };
    refusal();
    const [preparing, ...rest] = EXPORT;
    if (preparing) await this.run(params.operation, [preparing], EXPORT);
    if (this.codexStays === 'keyring') {
      throw new DaemonError(
        apiError('codex_sign_in_in_keyring', 'Codex keeps its sign-in in the keyring of the Linux'),
      );
    }
    if (this.codexStays === 'worktrees' && !params.withoutCodexWorktrees) {
      const count = { count: '3' };
      throw new DaemonError(
        apiError('codex_worktrees_left_out', 'a copy leaves 3 worktrees of Codex behind', count),
      );
    }
    await this.run(params.operation, rest, EXPORT);
    // The worker reads the seat off the disk too; what it packed is thrown away.
    refusal();
    return {
      path: params.path,
      summary: this.summary(params.path),
      leftOut: { kinds: [], sites: [] },
    };
  }

  private async inspect(params: OpenAccountArchive): Promise<AccountArchiveSummary> {
    // Refused as soon as the password opens the manifest, before the long read.
    this.refuseSeat('inspect');
    await this.run(params.operation, INSPECT);
    return this.summary(params.path);
  }

  private async restore(params: OpenAccountArchive): Promise<AccountArchiveImported> {
    this.refuseSeat('inspect');
    await this.run(params.operation, IMPORT);
    this.refuseSeat('import');
    throw new DaemonError(
      apiError('account_archive_conflict', 'the account already exists or an import is incomplete'),
    );
  }

  /** Refuses the file at `step` when it holds a company seat this user may not copy. */
  private refuseSeat(step: Exclude<MockSeatArchive, null>): void {
    if (this.seatArchive !== step) return;
    throw new DaemonError(copyRestricted('the account copy holds a company seat'));
  }

  private summary(path: string): AccountArchiveSummary {
    const { instances } = this.runtime.state;
    // One with Codex, where there is any: such a copy says more.
    const instance = (instances.find((each) => each.instance.hasCodex) ?? instances[0])?.instance;
    return {
      schema: 3,
      platform: 'macos',
      architecture: 'aarch64',
      createdAt: this.runtime.timestamp(),
      appVersion: '0.1.34',
      accountId: instance?.id ?? crypto.randomUUID(),
      name: instance?.name ?? path,
      slot: instance?.slot ?? 1,
      fileCount: 6,
      logicalBytes: 32 * GB,
      storedBytes: 11.8 * GB,
      includesLinux: true,
      includesBrowser: false,
      conversationScope: 'excluded',
      externalFolders: [],
      hasClaude: instance?.hasClaude ?? true,
      hasCodex: instance?.hasCodex ?? false,
    };
  }

  /** Reports each step as the daemon would; a cancel ends it with `cancelled`. */
  private run(operation: string | undefined, steps: Step[], all = steps): Promise<void> {
    const stages = all.map((step) => step.stage);
    const live = this.runtime.options.live;
    return new Promise((resolve, reject) => {
      let index = 0;
      let elapsed = 0;
      let stop = () => {};
      const report = (step: Step) => {
        if (!operation) return;
        const share = step.seconds > 0 ? Math.min(1, elapsed / (step.seconds * 1000)) : 1;
        // A little unevenness, as real disks have.
        const done = Math.round(step.total * share ** 1.05);
        this.runtime.emit({
          event: 'account.archive.progress',
          data: { operation, stage: step.stage, stages, done, total: step.total },
        });
      };
      const tick = () => {
        const step = steps[index];
        if (!step) {
          this.running = null;
          resolve();
          return;
        }
        report(step);
        elapsed += TICK;
        if (!live || elapsed > step.seconds * 1000) {
          index += 1;
          elapsed = 0;
        }
        stop = this.runtime.schedule(live ? TICK : 0, tick);
      };
      this.running = operation
        ? {
            operation,
            cancel: () => {
              stop();
              this.running = null;
              this.runtime.schedule(live ? 600 : 0, () =>
                reject(
                  new DaemonError(apiError('cancelled', 'account archive operation was cancelled')),
                ),
              );
            },
          }
        : null;
      tick();
    });
  }
}
