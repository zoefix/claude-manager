// Stands in for the Claude Manager bridge and the session beneath the plugin: it answers the
// plugin's calls as they would, and keeps what the plugin sent.
import type { On } from 'claude-code';
import { type Engine, mock } from 'claude-code/testing';

const SOCKET = '/bridge.sock';
/** How long the bridge holds a poll that has nothing to say, as the real one does. */
const POLL_MS = 20_000;
/** How long a held call with events waits, until the test lets it go. */
const HOLD_MS = 1;

export const QUESTION = {
  question: 'Which database?',
  header: 'Database',
  multiSelect: false,
  options: [
    { label: 'Postgres', description: 'The one in production.' },
    { label: 'SQLite', description: 'A file on disk.' },
  ],
};
export const ANSWERS = { 'Which database?': 'Postgres' };

interface View {
  /** What the view answers every request with; left out, the person has not answered yet. */
  answer?: unknown;
  /** What the managed settings hold. */
  policy?: Record<string, unknown>;
  /** What the settings merged over every source hold. */
  settings?: Record<string, unknown>;
  /** The directory the session starts in. */
  cwd?: string;
  /** Why the organization lets this plugin add no tool, when it does not. */
  toolsRefused?: string;
  /** What the rendezvous file holds, when not a bridge's socket and token. */
  rendezvous?: string;
  /** The session's model as each read finds it, when not Opus 5.5 throughout. */
  model?: () => string;
  /** Other files the plugin reads, by path. */
  files?: Record<string, string>;
  /** The Claude Code version the session runs, when not 2.1.325. */
  cli?: string;
  /** What the bridge says of the account's agents with its answer to hello, when there are more. */
  sessionAgents?: unknown;
}

/** A tool as the plugin registered it. */
interface Registered {
  name: string;
  description: string;
  inputSchema: { properties?: Record<string, Record<string, unknown>> };
}

function reply(status: number, body: unknown) {
  return { status, ok: status < 400, headers: {}, text: JSON.stringify(body) };
}

export function bridge(on: On, view: View = {}) {
  mock.env(on, { CM_RENDEZVOUS: '/rendezvous.json' });
  const clock = mock.clock(on);
  const events: Record<string, unknown>[] = [];
  const batches: Record<string, unknown>[][] = [];
  const requests: Record<string, unknown>[] = [];
  const cancels: Record<string, unknown>[] = [];
  let commands: Record<string, unknown>[] = [];
  let hello: Record<string, unknown> | undefined;
  let answer = view.answer;
  let calls = 0;
  let isOpen = true;
  let isGone = false;
  let refusedEvents = 0;
  let isHeld = false;
  let cwd = view.cwd ?? '/';
  let polls = 0;
  let refusedPolls = 0;
  const registered: Registered[] = [];
  on('fs.read', (_, e) => ({
    value:
      view.files?.[e.path] ?? view.rendezvous ?? JSON.stringify({ socket: SOCKET, token: 'test' }),
  }));
  on('session.version', () => ({ value: { version: view.cli ?? '2.1.325' } }));
  on('session.model', () => ({ value: view.model?.() ?? 'claude-opus-5-5' }));
  on('session.id', () => ({ value: 'session-1' }));
  on('session.cwd', () => ({ value: cwd }));
  on('settings.read', (_, e) => ({
    value: e.source === 'policy' ? (view.policy ?? {}) : (view.settings ?? {}),
  }));
  on('tool.register', (_, e) => {
    if (view.toolsRefused) return { deny: view.toolsRefused };
    registered.push(e as unknown as Registered);
    return { value: { tool: `mcp__cm__${e.name}` } };
  });
  // An ended bridge leaves no socket: the call fails before it reaches anything.
  on('fs.exists', (_, e) => ({ value: !(isGone && e.path === SOCKET) }));
  on('http.fetch', async (_, e, next) => {
    if (isGone) {
      calls += 1;
      return next(e);
    }
    const [path = '', query = ''] = e.url.replace('http://bridge', '').split('?');
    const body = typeof e.init?.body === 'string' ? JSON.parse(e.init.body) : undefined;
    calls += 1;
    if (path === '/hello') {
      hello = body;
      const { sessionAgents } = view;
      return { value: reply(200, { ok: true, ...(sessionAgents ? { sessionAgents } : {}) }) };
    }
    if (path === '/events' && refusedEvents > 0) {
      refusedEvents -= 1;
      return { value: reply(500, { error: 'busy' }) };
    }
    if (path === '/events') {
      batches.push(body);
      events.push(...body);
      if (isHeld) await clock.sleep(HOLD_MS);
    }
    if (path === '/commands') {
      if (isOpen && commands.length === 0) await clock.sleep(POLL_MS);
      const given = isOpen ? commands : [];
      commands = [];
      return { value: reply(isOpen ? 200 : 503, { commands: given }) };
    }
    if (path === '/permission') {
      requests.push(body);
      return { value: reply(200, { id: `p${requests.length}`, decision: 'pending' }) };
    }
    if (/^\/permission\/p\d+$/.test(path)) {
      polls += 1;
      if (refusedPolls > 0) {
        refusedPolls -= 1;
        return { value: reply(500, { error: 'busy' }) };
      }
      const wait = /(?:^|&)wait=(\d+)/.exec(query);
      if (answer === undefined) await clock.sleep(Math.min(POLL_MS, Number(wait?.[1] ?? POLL_MS)));
      return { value: reply(200, answer ?? { decision: 'pending' }) };
    }
    const cancelled = /^\/permission\/(p\d+)\/cancel$/.exec(path);
    if (cancelled) {
      cancels.push({ id: cancelled[1], ...(body ?? {}) });
      // An answer goes back with the prompt, but to a stop, which gives no reason.
      if (answer !== undefined && body?.reason) return { value: reply(200, answer) };
    }
    return { value: reply(200, { ok: true }) };
  });
  on('session.start', (_, e) => ({ cwd: e.cwd }));
  return {
    clock,
    open: (engine: Engine) =>
      engine.session.start({ cwd, surface: 'desktop', isInteractive: true }),
    /**
     * What `$.session.cwd()` answers from now on: where the session is, or, around a subagent's
     * call, where that subagent works.
     */
    move: (to: string) => {
      cwd = to;
    },
    hello: () => hello,
    /** How many calls the bridge has had from the plugin. */
    calls: () => calls,
    /** How many prompts the plugin has put to the view. */
    asked: () => requests.length,
    /** How many times the plugin asked the bridge whether a prompt was answered. */
    polled: () => polls,
    /** The tools the plugin registered, by the names it gave. */
    registered: () => registered.map((tool) => tool.name),
    /** Each registration of the tool `name`, the newest last. */
    offered: (name: string) => registered.filter((tool) => tool.name === name),
    /** What the plugin put to the view, request by request. */
    requested: () => requests,
    /** The requests the plugin took back, with why (`reason`), in order. */
    cancelled: () => cancels,
    /** The view sends a command; the plugin takes it at its next poll. */
    command: async (command: Record<string, unknown>) => {
      commands.push(command);
      await clock.advance(POLL_MS);
    },
    /** Each call with events the plugin made, as it made it. */
    batches: async () => {
      await clock.settle();
      return batches;
    },
    /** The bridge holds each call with events from now on, until `release`. */
    hold: () => {
      isHeld = true;
    },
    release: async () => {
      isHeld = false;
      await clock.advance(HOLD_MS);
    },
    /** The person answers what the view is asking; the plugin hears it at its next poll. */
    answer: async (decision: unknown) => {
      answer = decision;
      await clock.advance(POLL_MS);
    },
    /** What the plugin sent of the kinds named, in order, once all that is under way was sent. */
    sent: async (...kinds: string[]) => {
      await clock.settle();
      return events.filter((event) => kinds.includes(String(event.kind)));
    },
    /**
     * The bridge stops answering for `forMs`, then answers again; the link waits it out.
     */
    stall: async (forMs: number) => {
      isOpen = false;
      await clock.advance(POLL_MS + forMs);
      isOpen = true;
      await clock.advance(POLL_MS);
    },
    /** The bridge ends, its socket with it, and comes back only when `back` says so. */
    end: () => {
      isGone = true;
    },
    back: () => {
      isGone = false;
    },
    /** The bridge answers the next `count` calls with events with an error, keeping none. */
    refuseEvents: (count: number) => {
      refusedEvents = count;
    },
    /** The bridge answers the next `count` polls for an answer with an error. */
    refusePolls: (count: number) => {
      refusedPolls = count;
    },
    /** The bridge goes away: the link is given up after about ten minutes, so nothing waits. */
    close: async () => {
      isOpen = false;
      await clock.advance(POLL_MS + 11 * 60_000);
    },
  };
}
