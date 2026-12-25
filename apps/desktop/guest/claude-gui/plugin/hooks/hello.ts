// Introduces a chat tab's session to the bridge beside it. `CM_RENDEZVOUS` names the file that says
// where the bridge listens; a session without it is not a chat tab's and is left alone.
import type { EngineInterface, On, Tier } from 'claude-code';
import { call, openLink } from './channel.ts';
import { noteCli } from './expiry.ts';
import { noteAgents } from './sessions.ts';

const PROTOCOL = 2;
/** The version in plugin.json: tests/hello.test.ts fails when the two differ. */
const PLUGIN_VERSION = '0.1.31';

/** The tier the host seats this plugin in, once the host has named it. */
let seat: Exclude<Tier, 'core'> | null = null;

/**
 * The host names the caller of a `$` call, and the caller's tier, to every hook on that call but
 * the calling one. So this plugin's own read of its variable tells it where it sits.
 */
export function watchSeat(on: On) {
  on('env.get', { name: 'CM_RENDEZVOUS' }, ($, e, next) => {
    const { plugin, tier } = next.origin;
    if (plugin === $.plugin.name && tier !== 'core') seat = tier;
    return next(e);
  });
}

async function defaultEffort($: EngineInterface, model: string): Promise<string | null> {
  const perModel = (await $.settings.read({ key: 'modelSettings' })) as
    | Record<string, { effortLevel?: unknown }>
    | undefined;
  const level = perModel?.[model]?.effortLevel ?? (await $.settings.read({ key: 'effortLevel' }));
  return typeof level === 'string' ? level : null;
}

/** Whether managed settings are in force: the policy source holds any. Null when it cannot say. */
async function isManaged($: EngineInterface): Promise<boolean | null> {
  try {
    const policy: unknown = await $.settings.read({ source: 'policy' });
    if (typeof policy !== 'object' || policy === null) return null;
    return Object.keys(policy).length > 0;
  } catch {
    return null;
  }
}

/** Where the settings start new worktrees from: null when they do not say or cannot be read. */
async function baseRef($: EngineInterface): Promise<'fresh' | 'head' | null> {
  try {
    const worktree = (await $.settings.read({ key: 'worktree' })) as
      | { baseRef?: unknown }
      | null
      | undefined;
    const base = worktree?.baseRef;
    return base === 'fresh' || base === 'head' ? base : null;
  } catch {
    return null;
  }
}

async function readRendezvous($: EngineInterface, path: string) {
  const text = await $.fs.read(path);
  let found: { socket?: unknown; token?: unknown } | null;
  try {
    found = JSON.parse(text);
  } catch {
    // The file holds the bridge's token, and a parser's own message may quote what it read.
    throw new Error('the rendezvous file is not JSON');
  }
  if (typeof found?.socket !== 'string' || typeof found.token !== 'string') {
    throw new Error('the rendezvous file names no bridge');
  }
  return { socket: found.socket, token: found.token };
}

/** Opens the link and says hello. False without a rendezvous: the session is not a chat tab's. */
export async function connect($: EngineInterface, surface: string | null): Promise<boolean> {
  const rendezvous = await $.env.get('CM_RENDEZVOUS');
  if (!rendezvous) return false;
  const { socket, token } = await readRendezvous($, rendezvous);
  openLink(socket, token);
  const { version } = await $.session.version();
  noteCli(version);
  const sessionModel = await $.session.model();
  const greeted = await call($, 'POST', '/hello', {
    protocol: PROTOCOL,
    cli: version,
    surface,
    session: await $.session.id(),
    model: sessionModel,
    effort: await defaultEffort($, sessionModel),
    plugin: PLUGIN_VERSION,
    tier: seat,
    managed: await isManaged($),
    baseRef: await baseRef($),
  });
  noteAgents(greeted?.sessionAgents);
  return true;
}
