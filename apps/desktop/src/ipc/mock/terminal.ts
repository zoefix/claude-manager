import { commandOf } from '@/features/accounts/accountStatus';
import type { TerminalHandlers, TerminalSession } from '../client';
import { apiError, toApiError } from '../errors';
import type { AttachParams, BootPhase, SessionInfo, StreamEvent } from '../types';
import { readClaudeLaunch } from './claudeLaunch';
import { MockCliSession, readLaunchMode } from './cli';
import type { MockInstance } from './fixtures';
import { sharedFolderFor } from './folderHandlers';
import type { Lifecycle } from './lifecycle';
import type { MockRuntime } from './runtime';
import { createClaudeProgram } from './scripts/claude';
import { createCodexProgram } from './scripts/codex';
import type { ProgramContext, ScriptProgram } from './scripts/program';
import { createShellProgram } from './scripts/shell';
import type { MockLaunch, MockProcess, MockWorktrees } from './worktrees';

/**
 * Input typed while the account boots is kept up to the daemon's 64 KiB limit
 * (`MAX_EARLY_INPUT`): a write that would go past it is dropped whole.
 */
const MAX_PENDING_INPUT = 64 * 1024;

export function attachTerminal(
  runtime: MockRuntime,
  lifecycle: Lifecycle,
  worktrees: MockWorktrees,
  params: AttachParams,
  handlers: TerminalHandlers,
): TerminalSession {
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  let closed = false;
  let program: ScriptProgram | null = null;
  let session: SessionInfo | null = null;
  let pending = '';
  /** The session told the client it runs: from then on input reaches the program whole. */
  let isReady = false;
  let columns = params.tty?.cols ?? 80;
  let stopListening: (() => void) | null = null;
  const args = 'claude' in params.program ? params.program.claude.args : null;
  const argv = 'shell' in params.program ? params.program.shell.argv : null;
  const codex = argv?.[0] === 'codex' ? argv.slice(1) : null;
  const asked = args ? readClaudeLaunch(args) : null;
  // A starting `claude` is told to the mock's git now: the worktree it starts in, or resumes in.
  const launch: MockLaunch | null = asked ? worktrees.launch(params.cwd, asked) : null;
  /** The program as the mock's git sees it: something with its directory in a folder. */
  const running: MockProcess = launch ?? worktrees.run(params.cwd);

  const emit = (event: StreamEvent) => {
    if (!closed) handlers.onEvent(event);
  };
  const finish = (event: StreamEvent) => {
    emit(event);
    closed = true;
    program?.dispose();
    stopListening?.();
    running.end();
  };

  const removeSession = () => {
    if (!session) return;
    const { id, instance } = session;
    session = null;
    const before = runtime.state.sessions.length;
    runtime.state.sessions = runtime.state.sessions.filter((other) => other.id !== id);
    if (runtime.state.sessions.length === before) return;
    runtime.emit({ event: 'session.closed', data: { instance, session: id } });
    const entry = runtime.state.instances.find((candidate) => candidate.instance.id === instance);
    if (entry) runtime.setStatus(entry, { sessions: runtime.sessionCount(instance) });
  };

  const exit = (code: number) => {
    removeSession();
    finish({ exit: { code } });
  };

  function contextFor(entry: MockInstance): ProgramContext {
    const proxy = runtime.state.proxies.find(
      (candidate) => candidate.proxy.id === entry.instance.proxyId,
    );
    return {
      write: (text) => {
        if (!closed) handlers.onData(encoder.encode(text));
      },
      exit,
      schedule: (milliseconds, task) => {
        runtime.schedule(milliseconds, () => {
          if (!closed) task();
        });
      },
      columns: () => columns,
      cwd: params.cwd,
      account: {
        name: entry.instance.name,
        command: commandOf(entry),
        email: entry.status.signedInAs,
        proxyName: proxy?.proxy.name ?? null,
        exitIp: proxy?.behavior.exitIp ?? null,
      },
    };
  }

  function open(entry: MockInstance): void {
    if (closed) return;
    session = {
      id: crypto.randomUUID(),
      instance: entry.instance.id,
      kind: 'claude' in params.program ? 'claude' : 'shell',
      ...(codex ? { provider: 'codex' as const } : {}),
      client: 'gui',
      cwd: params.cwd,
      origin: params.origin || 'Claude Manager',
      startedAt: runtime.timestamp(),
    };
    runtime.state.sessions.push(session);
    runtime.emit({ event: 'session.opened', data: structuredClone(session) });
    runtime.setStatus(entry, { sessions: runtime.sessionCount(entry.instance.id) });
    stopListening = lifecycle.onSessionEnd((ended) => {
      if (ended.id !== session?.id) return;
      session = null;
      emit({
        notice: { code: 'instance_stopping', instance: entry.instance.id },
      });
      finish({ exit: { signal: 'HUP' } });
    });
    // A client may write as soon as it hears this: what it writes is kept for the program.
    isReady = true;
    emit({ ready: {} });
    const context = contextFor(entry);
    if (launch && args && asked) {
      const shared = new MockCliSession();
      shared.launch(readLaunchMode(args));
      program = createClaudeProgram({ ...context, cwd: launch.cwd }, launch.failure, shared);
    } else {
      program = codex ? createCodexProgram(context, codex) : createShellProgram(context);
    }
    program.start();
    if (pending) {
      program.input(pending);
      pending = '';
    }
  }

  async function begin(): Promise<void> {
    await runtime.sleep(Math.max(60, runtime.options.latency));
    if (closed) return;
    let entry: MockInstance;
    try {
      entry = runtime.findInstance(params.instance);
    } catch (error) {
      finish({ error: toApiError(error) });
      return;
    }
    const folder = sharedFolderFor(runtime, entry.instance.id, params.cwd);
    if (!folder) {
      finish({
        error: apiError('folder_not_shared', `${params.cwd} is not shared with the account`, {
          path: params.cwd,
          account: commandOf(entry),
          suggestion: params.cwd,
        }),
      });
      return;
    }
    if (folder.state !== 'ok') {
      const code =
        folder.state === 'missing'
          ? 'folder_missing'
          : folder.state === 'changed'
            ? 'folder_changed'
            : 'folder_access_denied';
      finish({ error: apiError(code, `${folder.path} cannot be used`, { path: folder.path }) });
      return;
    }
    if (entry.status.state.kind !== 'running') {
      const refusal = lifecycle.startGuard?.(entry);
      if (refusal) {
        finish({ error: refusal });
        return;
      }
      let lastPhase: BootPhase | null = null;
      const unsubscribe = runtime.subscribe((event) => {
        if (event.event !== 'instance.status' || event.data.instance !== entry.instance.id) return;
        const state = event.data.status.state;
        if (state.kind === 'starting' && state.phase !== lastPhase && !closed) {
          lastPhase = state.phase;
          emit({ progress: { phase: state.phase } });
        }
      });
      const settled = await lifecycle.start(entry);
      unsubscribe();
      if (closed) return;
      if (settled.state.kind === 'failed') {
        finish({ error: settled.state.error });
        return;
      }
      if (settled.state.kind !== 'running') {
        finish({ error: apiError('cancelled', 'the account stopped while starting') });
        return;
      }
    }
    if ('claude' in params.program && !(await setUpFinished(entry))) return;
    open(entry);
  }

  /** Waits for Claude Code's first-time install; false when the session ended instead. */
  async function setUpFinished(entry: MockInstance): Promise<boolean> {
    const done = () => entry.status.setup === undefined || entry.status.setup.kind === 'done';
    if (done()) return true;
    emit({ progress: { phase: 'firstTimeSetup' } });
    const settled = await new Promise<'done' | 'stopped'>((resolve) => {
      const unsubscribe = runtime.subscribe((event) => {
        if (event.event !== 'instance.status' || event.data.instance !== entry.instance.id) return;
        const left = event.data.status.state.kind !== 'running';
        if (!left && !done()) return;
        unsubscribe();
        resolve(left ? 'stopped' : 'done');
      });
    });
    if (closed) return false;
    if (settled === 'stopped') {
      finish({ error: apiError('cancelled', 'the account stopped before the session could open') });
      return false;
    }
    return true;
  }

  void begin();

  return {
    pasteImage: () =>
      Promise.reject(apiError('invalid_request', 'image paste requires the desktop app')),
    captureClipboardImage: () => Promise.resolve(null),
    write(data) {
      if (closed) return;
      const text = typeof data === 'string' ? data : decoder.decode(data);
      if (program) program.input(text);
      else if (isReady || pending.length + text.length <= MAX_PENDING_INPUT) pending += text;
    },
    resize(cols) {
      columns = cols;
      program?.resize();
    },
    ack() {
      // The mock never produces enough output to need flow control.
    },
    close() {
      if (closed) return;
      closed = true;
      program?.dispose();
      stopListening?.();
      running.end();
      removeSession();
    },
  };
}
