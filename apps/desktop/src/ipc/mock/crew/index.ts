// 協作's methods as the daemon answers them (docs/crew.md), on sample data.
import type { InstanceId } from '../../types';
import type { MockRuntime } from '../runtime';
import { approvalHandlers } from './approvals';
import { boardFromUrl, boardHandlers, showBoard } from './board';
import { type CodexScene, CrewCodex } from './codex';
import { dashboardHandlers } from './dashboard';
import { directoryHandlers } from './directory';
import { nextAccountFromUrl, showNextAccount } from './nextAccount';
import { opsHandlers } from './opsHandlers';
import { crewIds, goalIds } from './samples';
import { showcase } from './showcase';
import { CrewState, type Handlers, refused } from './state';
import { showVerify, verifyFromUrl } from './verifySamples';
import { workHandlers } from './work';

/** `?crewOps`: the preview with tasks and settings in every state of 協作. */
function opsFromUrl(): boolean {
  if (typeof window === 'undefined') return false;
  return new URLSearchParams(window.location.search).has('crewOps');
}

export class MockCrew extends CrewState {
  private readonly codex = new CrewCodex(this);
  private isShowcase = false;
  private isBoardShown = false;

  constructor(runtime: MockRuntime) {
    super(runtime);
    if (opsFromUrl()) this.showOps();
    if (boardFromUrl()) this.showBoard();
    if (verifyFromUrl()) showVerify(this);
    if (nextAccountFromUrl()) runtime.schedule(0, () => this.showNextAccount());
  }

  /** For tests and the preview (`?crewBoard`): the sample board, once. */
  showBoard(): void {
    if (this.isBoardShown) return;
    this.isBoardShown = true;
    showBoard(this);
  }

  /** For tests and the preview (`?crewNextAccount`): work that went on with the next account's. */
  showNextAccount(): void {
    showNextAccount(this, () => this.codex.follow());
  }

  /** For tests and the preview: add what `showcase.ts` holds, once. */
  showOps(): void {
    if (this.isShowcase) return;
    this.isShowcase = true;
    showcase(this);
  }

  /**
   * For tests and the preview (`?crewCodex`): the Codex of an account that has it gets a card and
   * a task, once.
   */
  showCodex(scene: CodexScene = 'working'): void {
    this.codex.show(scene);
  }

  /** The usage of the account's Codex was read, `ago` milliseconds ago in tests. */
  readCodex(instance: InstanceId, ago = 0): void {
    this.codex.wasRead(instance, ago);
  }

  handlers(): Handlers {
    const handlers: Handlers = {
      ...directoryHandlers(this),
      ...workHandlers(this),
      ...opsHandlers(this),
      ...approvalHandlers(this),
      ...dashboardHandlers(this),
      ...boardHandlers(this),
    };
    const guarded = Object.entries(handlers).map(([method, handler]) => [
      method,
      (params: never) => {
        if (!this.isUnreadable) {
          // Asked before the news of an account came round, it tells of it all the same.
          this.codex.follow();
          return (handler as (params: never) => unknown)(params);
        }
        throw refused('internal', '協作 cannot run: its projects and goals could not be read', {
          reason: 'crew_unreadable',
        });
      },
    ]);
    return Object.fromEntries(guarded) as Handlers;
  }
}

const crews = new WeakMap<MockRuntime, MockCrew>();
let latest: MockCrew | null = null;

/** For tests: the crew of the mock made last. */
export function latestMockCrew(): MockCrew | null {
  return latest;
}

export function crewOf(runtime: MockRuntime): MockCrew {
  let crew = crews.get(runtime);
  if (!crew) {
    crew = new MockCrew(runtime);
    crews.set(runtime, crew);
    latest = crew;
  }
  return crew;
}

export { crewIds, goalIds };
