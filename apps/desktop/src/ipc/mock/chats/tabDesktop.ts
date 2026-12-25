// A chat tab's desktop frame and its `chat.desktopCommand`s in the preview: refreshes are taken
// and the frame comes again, fast mode and the output style answer as the developer page's
// switches say (their outcomes in the frame), Ultracode turns on and off. Codex takes another speed
// at once and what waits as it works, and its commands that go on can be stopped; there are no
// other tasks, menus or requests of the app's to act on.
import type {
  ApiError,
  ChatDesktop,
  ChatDesktopCommand,
  ChatRef,
  ClaudeEngine,
  DesktopAction,
} from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockChatSwitches } from '../chatSwitches';
import { MOCK_LATEST_CLAUDE_VERSION } from '../claudeVersion';
import type { MockRuntime } from '../runtime';
import { cardEntries } from './codexCards';
import { setTier, speedsOf } from './codexSpeeds';
import { endTask, runningTask } from './codexTasks';
import {
  codexFrame,
  FAST_REFUSAL,
  noteOutcome,
  outputStylesOf,
  STYLE_LOCKED,
  tabFrame,
} from './desktopFrame';
import type { TabChat } from './tabChat';

/** How long the CLI takes to answer a command the daemon typed. */
const ANSWER_MS = 300;
/** What a conversation with Codex has nothing of. */
const CLAUDE_ONLY: readonly DesktopAction['kind'][] = [
  'setFast',
  'setOutputStyle',
  'setUltracode',
  'setEngine',
  'answerAppRequest',
];
/** And what only one with Codex has. */
const CODEX_ONLY: readonly DesktopAction['kind'][] = ['setTier', 'tellNow'];

export class TabDesktop {
  constructor(
    private readonly runtime: MockRuntime,
    private readonly switches: MockChatSwitches,
    /** What waits goes to Codex while it works. */
    private readonly tellNow: (tab: TabChat) => void,
    private readonly engines: {
      engineFor(instance: string, choice: ClaudeEngine | undefined): ClaudeEngine;
      refusal(instance: string, choice: ClaudeEngine | undefined): ApiError | null;
      /** Its `claude` starts again; `done` once the new one said hello. */
      relaunch(tab: TabChat, done: () => void): void;
    } | null = null,
    /** The Claude Code version the tab's account runs. */
    private readonly cliOf: (tab: TabChat) => string = () => MOCK_LATEST_CLAUDE_VERSION,
  ) {}

  /** The frame once its `claude` said hello; null before. */
  frame(tab: TabChat, chat: ChatRef = tab.chat): ChatDesktop | null {
    if (!tab.isReady) return null;
    if (tab.provider === 'codex') {
      const frame = codexFrame(chat, tab.launch.cwd, speedsOf(tab), {
        cards: cardEntries(tab.cards),
        tasks: tab.tasks,
        outcomes: tab.settings.outcomes,
      });
      const since = tab.turn?.order === 'compact' ? tab.status.turnStartedAt : undefined;
      return since ? { ...frame, compactingSince: since } : frame;
    }
    const frame = tabFrame(
      chat,
      this.cliOf(tab),
      tab.settings,
      this.switches.current,
      tab.earlier !== null,
    );
    return { ...frame, engine: tab.engine };
  }

  /** Every watcher gets the frame anew. */
  show(tab: TabChat): void {
    for (const watcher of tab.watchers) {
      const frame = this.frame(tab, watcher.chat);
      if (frame) watcher.handlers.onDesktop?.(frame);
    }
  }

  command(tab: TabChat, { action, key }: ChatDesktopCommand): null {
    if (!tab.isReady) {
      throw new DaemonError(
        apiError('busy', 'the conversation is not ready', { reason: 'notReady' }),
      );
    }
    const isCodex = tab.provider === 'codex';
    if (isCodex && action.kind === 'closeMenu') return null;
    if ((isCodex ? CLAUDE_ONLY : CODEX_ONLY).includes(action.kind)) {
      throw new DaemonError(
        apiError('invalid_request', 'the session does not offer that', { reason: 'notOffered' }),
      );
    }
    switch (action.kind) {
      case 'refresh':
      case 'reconnectMcp':
        this.later(tab, () => {});
        return null;
      case 'setFast':
        this.later(tab, () => this.setFast(tab, key, action.isOn));
        return null;
      case 'setOutputStyle':
        this.later(tab, () => this.setStyle(tab, key, action.name));
        return null;
      case 'setUltracode':
        this.later(tab, () => {
          tab.settings.isUltracode = action.isOn;
          noteOutcome(tab.settings, { key, action: 'setUltracode', result: 'done' });
        });
        return null;
      case 'setEngine':
        this.setEngine(tab, action.engine);
        return null;
      case 'setTier':
        setTier(tab, action.tier);
        this.show(tab);
        return null;
      case 'tellNow':
        this.tellNow(tab);
        return null;
      case 'stopTask': {
        const task = runningTask(tab, action.task);
        if (!task) throw new DaemonError(apiError('not_found', 'no such task'));
        this.later(tab, () => {
          endTask(tab, runningTask(tab, task.id) ?? task, this.runtime.timestamp());
          noteOutcome(tab.settings, { key, action: 'stopTask', result: 'done' });
        });
        return null;
      }
      case 'closeMenu':
        throw new DaemonError(apiError('not_found', 'no menu holds the terminal'));
      default:
        throw new DaemonError(apiError('not_found', 'no such request'));
    }
  }

  private setFast(tab: TabChat, key: string, isOn: boolean): void {
    const { fastMode } = this.switches.current;
    // Only turning it on needs usage credits.
    if (fastMode === 'refused' && isOn) {
      noteOutcome(tab.settings, { key, action: 'setFast', result: 'failed', reason: FAST_REFUSAL });
      return;
    }
    tab.settings.isFast = isOn;
    if (fastMode !== 'silent')
      noteOutcome(tab.settings, { key, action: 'setFast', result: 'done' });
  }

  private setStyle(tab: TabChat, key: string, asked: string): void {
    const fail = (reason: string) =>
      noteOutcome(tab.settings, { key, action: 'setOutputStyle', result: 'failed', reason });
    if (this.switches.current.outputStyles === 'locked') {
      fail(STYLE_LOCKED);
      return;
    }
    const name = outputStylesOf(this.switches.current).find(
      (style) => style.toLowerCase() === asked.trim().toLowerCase(),
    );
    if (!name) {
      fail(`Unknown output style: ${asked}`);
      return;
    }
    tab.settings.outputStyle = name === 'default' ? null : name;
    noteOutcome(tab.settings, { key, action: 'setOutputStyle', result: 'done' });
  }

  /** Refused as a start would be; else `claude` starts again once the turn is over. */
  private setEngine(tab: TabChat, choice: ClaudeEngine | undefined): void {
    const { engines } = this;
    if (!engines) return;
    const { instance } = tab.chat;
    const refusal = engines.refusal(instance, choice);
    if (refusal) throw new DaemonError(refusal);
    const engine = engines.engineFor(instance, choice);
    const chosen = choice ? { choice } : {};
    tab.engine = { ...chosen, engine: tab.engine.engine, isSwitching: true };
    this.show(tab);
    const restart = () => {
      if (tab.isOver) return;
      if (tab.turn) {
        this.runtime.schedule(ANSWER_MS, restart);
        return;
      }
      engines.relaunch(tab, () => {
        tab.engine = { ...chosen, engine };
      });
    };
    restart();
  }

  /** The CLI answers in a moment, and the frame comes again with what it said. */
  private later(tab: TabChat, task: () => void): void {
    this.runtime.schedule(ANSWER_MS, () => {
      if (tab.isOver) return;
      task();
      this.show(tab);
    });
  }
}
