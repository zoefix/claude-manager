// A chat tab's switches as the preview's daemon makes them: a plain mode, the model and the effort
// change at once; full access comes only with a launch, so going into it or out of it starts
// `claude` again (`crates/cm-chat/src/conversation/relaunch.rs`): `switching` says where to while
// the old one ends and the new one starts in the same host, and a new one that ends before its
// hello sends the conversation back to the mode it had, with a `mode_switch_failed` notice.
// With Codex each of them goes along with the next turn: `switching` holds them while one runs.
import type { ChatCommandResult, ModelChoice, PermissionModeId, Switching } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import { modelControls } from '../claudeModels';
import type { MockRuntime } from '../runtime';
import type { ChatLog } from './chatLog';
import { codexModelControls, isCodexModel } from './codexModels';
import { cliModeOf, type Relaunch, type TabChat } from './tabChat';

/** What the new `claude` prints when the developer page made it fail. */
const RELAUNCH_FAILURE = 'Error: could not resume the session: the record is being written';

export interface RelaunchHooks {
  /** Ends the old `claude`: the window watching its terminal is told so. */
  begin(tab: TabChat): void;
  /** Starts the new `claude` in `mode`; `failure` is what it prints before it ends. */
  start(tab: TabChat, mode: PermissionModeId, failure: string | null): void;
  /** The new `claude` said hello. */
  ready(tab: TabChat): void;
  /** Whatever the turn was doing ends with the old `claude`. */
  interrupt(tab: TabChat): void;
}

const busy = (reason: string) =>
  new DaemonError(apiError('busy', 'the conversation cannot take that now', { reason }));

const notOffered = () =>
  new DaemonError(
    apiError('invalid_request', 'the session does not offer that', { reason: 'notOffered' }),
  );

export class TabModes {
  private isFailureDue = false;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
    private readonly hooks: RelaunchHooks,
  ) {}

  /** The next relaunch's `claude` ends before its hello. */
  failNextRelaunch(): void {
    this.isFailureDue = true;
  }

  setMode(tab: TabChat, mode: PermissionModeId, confirmDangerous: boolean): ChatCommandResult {
    this.checkFree(tab);
    if (mode === 'bypass' && !confirmDangerous) {
      throw new DaemonError(apiError('invalid_request', 'full access needs confirmDangerous'));
    }
    if (!tab.controls.modes.includes(mode)) {
      throw new DaemonError(
        apiError('invalid_request', 'the session does not offer that', { reason: 'notOffered' }),
      );
    }
    if (tab.provider === 'codex') return this.setNext(tab, { mode });
    const from = tab.controls.mode ?? 'default';
    if (mode === from) return { outcome: 'done' };
    if (mode === 'bypass' || from === 'bypass') {
      this.relaunch(tab, { mode, from, isFallback: false });
      return { outcome: 'done' };
    }
    tab.cli.setMode(cliModeOf(mode));
    this.setControls(tab, { mode });
    return { outcome: 'done' };
  }

  setModel(tab: TabChat, model: string): ChatCommandResult {
    this.checkFree(tab);
    if (tab.provider === 'codex') {
      if (!isCodexModel(model)) throw notOffered();
      const wanted = tab.controls.switching?.effort ?? tab.controls.effort;
      const { effort } = codexModelControls(model, wanted);
      return this.setNext(tab, { model, ...(effort ? { effort } : {}) });
    }
    this.setControls(tab, { ...modelControls(tab.controls.models, model), pickedModel: model });
    return { outcome: 'done' };
  }

  /** Its account's Claude Code offers something else from now on. */
  offer(tab: TabChat, models: readonly ModelChoice[]): void {
    if (tab.provider === 'codex') return;
    this.setControls(tab, modelControls(models, tab.controls.model));
  }

  setEffort(tab: TabChat, level: string): ChatCommandResult {
    this.checkFree(tab);
    if (!tab.controls.efforts.includes(level)) {
      throw new DaemonError(
        apiError('invalid_request', 'the session does not offer that', { reason: 'notOffered' }),
      );
    }
    if (tab.provider === 'codex') return this.setNext(tab, { effort: level });
    this.setControls(tab, { effort: level });
    return { outcome: 'done' };
  }

  /** The turn is over: what was picked meanwhile is what the next one goes with. */
  turnEnded(tab: TabChat): void {
    if (tab.provider === 'codex' && tab.controls.switching) this.setNext(tab, {});
  }

  /** `claude` starts again as it is, for another sign-in. */
  relaunchInPlace(tab: TabChat, onReady: () => void): void {
    const mode = tab.controls.mode ?? 'default';
    this.relaunch(tab, { mode, from: mode, isFallback: false, onReady });
  }

  private checkFree(tab: TabChat): void {
    if (tab.relaunch) throw busy('switching');
    if (!tab.isReady) throw busy('notReady');
  }

  private setControls(tab: TabChat, change: Partial<TabChat['controls']>): void {
    tab.controls = { ...tab.controls, ...change };
    this.log.emit(tab, { kind: 'controlsChanged', controls: tab.controls });
  }

  /** Codex goes with `change` from its next turn on, whatever it is doing now. */
  private setNext(tab: TabChat, change: Switching): ChatCommandResult {
    const { switching, ...now } = tab.controls;
    const next: Switching = { ...switching, ...change };
    const { efforts } = codexModelControls(next.model ?? now.model);
    if (tab.turn) {
      const waits = Object.entries(next).filter(
        ([setting, value]) => now[setting as keyof Switching] !== value,
      );
      const left = waits.length > 0 ? { switching: Object.fromEntries(waits) } : {};
      tab.controls = { ...now, ...left, efforts };
    } else {
      const picked = next.model ? { pickedModel: next.model } : {};
      tab.controls = { ...now, ...next, ...picked, efforts };
    }
    this.log.emit(tab, { kind: 'controlsChanged', controls: tab.controls });
    return { outcome: 'done' };
  }

  /** The old `claude` ends, the new one starts in `relaunch.mode`, and says hello or not. */
  private relaunch(tab: TabChat, relaunch: Relaunch): void {
    const { live } = this.runtime.options;
    this.hooks.interrupt(tab);
    tab.relaunch = relaunch;
    if (!relaunch.onReady) {
      const { switching: _before, ...controls } = tab.controls;
      this.setControls(tab, { ...controls, switching: { mode: relaunch.mode } });
    }
    this.hooks.begin(tab);
    this.runtime.schedule(live ? 900 : 100, () => {
      if (tab.relaunch !== relaunch || tab.isOver) return;
      const fails = !relaunch.isFallback && this.isFailureDue;
      if (fails) this.isFailureDue = false;
      this.hooks.start(tab, relaunch.mode, fails ? RELAUNCH_FAILURE : null);
      this.runtime.schedule(live ? 1400 : 400, () => {
        if (tab.relaunch !== relaunch || tab.isOver) return;
        if (fails) this.failed(tab, relaunch);
        else this.relaunched(tab, relaunch);
      });
    });
  }

  /** The new `claude` said hello: the conversation goes on in the mode asked for. */
  private relaunched(tab: TabChat, relaunch: Relaunch): void {
    tab.relaunch = null;
    const { switching: _done, ...controls } = tab.controls;
    tab.controls = { ...controls, mode: relaunch.mode };
    this.log.emit(tab, { kind: 'controlsChanged', controls: tab.controls });
    relaunch.onReady?.();
    this.hooks.ready(tab);
  }

  /** It ended before its hello: back to the mode before, once. */
  private failed(tab: TabChat, relaunch: Relaunch): void {
    this.log.add(tab, {
      kind: 'notice',
      code: 'mode_switch_failed',
      params: { detail: relaunch.mode },
    });
    this.relaunch(tab, { mode: relaunch.from, from: relaunch.from, isFallback: true });
  }
}
