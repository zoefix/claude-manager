// The accounts' two sign-ins in the preview (docs/engines.md): how each stands, and authorizing
// Claude Code in the account's browser, step by step, with every way it can end.
import {
  type DesktopSignIn,
  enginesOf,
  type KnownEngines,
  needOf,
  resolveEngine,
} from '@/features/engines/engineModel';
import { apiError, DaemonError } from '../errors';
import { removeBy, upsertBy } from '../events';
import type { Methods } from '../methods';
import type {
  ApiError,
  ClaudeEngine,
  ClaudeEngineState,
  ClaudeEngines,
  EngineAuthorization,
  EngineAuthorizationState,
  EngineOffer,
  InstanceStatus,
} from '../types';
import { crewOf } from './crew';
import { noteEngines } from './crew/engines';
import type { MockInstance } from './fixtures';
import { fromUrl } from './fromUrl';
import type { MockRuntime } from './runtime';
import { CHROME_NOT_INSTALLED } from './signIns';

/**
 * How an account's two sign-ins can stand. The `offer…` ones are right after somebody signed in to
 * Claude Desktop, with the question about it open: `offerUnnamed` before anyone knows as whom,
 * `offerReturned` before anyone knows whether it is the same account as last time.
 */
export const MOCK_ENGINE_CASES = [
  'cliOnly',
  'desktopOnly',
  'desktopReady',
  'both',
  'bothUnauthorized',
  'same',
  'changed',
  'cliEnded',
  'desktopEnded',
  'desktopApi',
  'desktopUnsure',
  'nobody',
  'offerUnnamed',
  'offerReturned',
  'offerDesktopOnly',
  'offerBoth',
  'offerCliEnded',
] as const;
export type MockEngineCase = (typeof MOCK_ENGINE_CASES)[number];

/**
 * How the next authorization goes: well, or one of the ways it does not. `installs` has the
 * account's Chrome installed first and then goes well; with `installFails` it cannot be.
 */
export const MOCK_AUTHORIZATION_ENDS = [
  'done',
  'installs',
  'codeRefused',
  'wrongAccount',
  'failed',
  'installFails',
  'expired',
] as const;
export type MockAuthorizationEnd = (typeof MOCK_AUTHORIZATION_ENDS)[number];

const CLI_EMAIL = 'hello@example.net';
const DESKTOP_EMAIL = 'studio@example.com';
const OTHER_EMAIL = 'someone@example.org';
const PAGE =
  'https://claude.ai/oauth/authorize?code=true&client_id=mock&redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback&state=mock';
const MAX_CODE_CHARS = 512;

const OUT: ClaudeEngineState = { state: 'signed_out' };
const ready = (email: string): ClaudeEngineState => ({ state: 'ready', email });
const unauthorized = (email: string): ClaudeEngineState => ({
  state: 'needs_authorization',
  email,
});
const ended = (email: string): ClaudeEngineState => ({ state: 'ended', email });

/** What 自動 comes to, as the daemon has it: Claude Code's own sign-in, also once that ended. */
function autoOf({ cli, desktop }: Pick<ClaudeEngines, 'cli' | 'desktop'>): ClaudeEngine | null {
  if (cli.state !== 'signed_out') return 'cli';
  return desktop.state === 'signed_out' ? null : 'desktop';
}

function made(cli: ClaudeEngineState, desktop: ClaudeEngineState): ClaudeEngines {
  const auto = autoOf({ cli, desktop });
  return { cli, desktop, ...(auto ? { auto } : {}) };
}

/** Claude Desktop named no account. */
const unnamed = (cli: ClaudeEngineState, desktopSignIn: DesktopSignIn): KnownEngines => ({
  ...made(cli, OUT),
  desktopSignIn,
});

const CASES: Readonly<Record<MockEngineCase, KnownEngines>> = {
  cliOnly: made(ready(CLI_EMAIL), OUT),
  desktopOnly: made(OUT, unauthorized(DESKTOP_EMAIL)),
  desktopReady: made(OUT, ready(DESKTOP_EMAIL)),
  both: made(ready(CLI_EMAIL), ready(DESKTOP_EMAIL)),
  bothUnauthorized: made(ready(CLI_EMAIL), unauthorized(DESKTOP_EMAIL)),
  same: { ...made(ready(CLI_EMAIL), ready(CLI_EMAIL)), isOneSignIn: true },
  changed: made(OUT, { ...unauthorized(DESKTOP_EMAIL), authorizedAs: OTHER_EMAIL }),
  cliEnded: made(ended(CLI_EMAIL), OUT),
  desktopEnded: made(OUT, ended(DESKTOP_EMAIL)),
  desktopApi: unnamed(OUT, 'api'),
  desktopUnsure: unnamed(ready(CLI_EMAIL), 'unsure'),
  nobody: made(OUT, OUT),
  offerUnnamed: made(OUT, OUT),
  offerReturned: made(OUT, unauthorized(DESKTOP_EMAIL)),
  offerDesktopOnly: made(OUT, unauthorized(DESKTOP_EMAIL)),
  offerBoth: made(ready(CLI_EMAIL), unauthorized(DESKTOP_EMAIL)),
  offerCliEnded: made(ended(CLI_EMAIL), unauthorized(DESKTOP_EMAIL)),
};

/** What the account's people are asked in a case; nothing in the others. */
const OFFERS: Readonly<Partial<Record<MockEngineCase, Omit<EngineOffer, 'instance'>>>> = {
  offerUnnamed: { engine: 'cli' },
  offerReturned: { engine: 'cli' },
  offerDesktopOnly: { engine: 'desktop', email: DESKTOP_EMAIL },
  offerBoth: { engine: 'desktop', email: DESKTOP_EMAIL },
  offerCliEnded: { engine: 'desktop', email: DESKTOP_EMAIL },
};

/** The account's status as `engines` make it. */
function statusOf(engines: ClaudeEngines): Partial<InstanceStatus> {
  const { cli, desktop } = engines;
  const isDesktops = cli.state === 'signed_out' && desktop.state !== 'signed_out';
  return {
    engines,
    signedInAs: cli.email ?? desktop.email ?? null,
    signedInFromDesktop: isDesktops || undefined,
    signInEnded: cli.state === 'ended' || undefined,
  };
}

const REFUSALS = {
  authorize: 'engine_not_authorized',
  ended: 'engine_sign_in_ended',
  signIn: 'engine_signed_out',
  nobody: 'engine_signed_out',
} as const;

export interface EnginesDeps {
  runtime: MockRuntime;
  /** Starts the account unless it runs; false when it did not come up. */
  startAccount(instance: string): Promise<boolean>;
}

export class MockEngines {
  private readonly runtime: MockRuntime;
  private next: MockAuthorizationEnd = 'done';

  constructor(private readonly deps: EnginesDeps) {
    this.runtime = deps.runtime;
    // `?engines=both` puts account 2 in a case from the start, `?engineAuth=wrongAccount` has
    // authorizations go that way.
    const first = fromUrl('engines', MOCK_ENGINE_CASES);
    const end = fromUrl('engineAuth', MOCK_AUTHORIZATION_ENDS);
    if (end) this.next = end;
    if (first) this.runtime.schedule(0, () => this.play(2, first));
  }

  handlers(): Partial<{
    [M in Extract<keyof Methods, `engine.${string}`>]: (
      params: Methods[M]['params'],
    ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
  }> {
    return {
      'engine.authorize': ({ instance, engine, isSso }) => this.authorize(instance, engine, isSso),
      'engine.submitCode': ({ id, code }) => this.submit(id, code),
      'engine.openPage': ({ id }) => {
        // As `browser.open` with the page: it goes to the account's Google Chrome.
        const { instance } = this.find(id);
        this.runtime.showChrome(instance);
        return this.runtime.browserStatus(instance);
      },
      'engine.cancel': ({ id }) => {
        const found = this.runtime.state.authorizations.find((each) => each.id === id);
        if (found && !isOver(found.state)) this.move(found, { kind: 'cancelled' });
        return null;
      },
      'engine.refresh': ({ instance }) => enginesOf(this.runtime.findInstance(instance).status),
      'engine.signOut': ({ instance, engine }) => {
        const entry = this.runtime.findInstance(instance);
        const before = enginesOf(entry.status);
        const { email } = before[engine];
        const left = engine === 'cli' ? OUT : email ? unauthorized(email) : OUT;
        const next = made(
          engine === 'cli' ? left : before.cli,
          engine === 'desktop' ? left : before.desktop,
        );
        this.put(entry, next);
        return next;
      },
      'engine.declineOffer': ({ instance }) => {
        this.ask(this.runtime.findInstance(instance).instance.id);
        return null;
      },
    };
  }

  /** The engine a conversation of the account starts with. */
  engineFor(instance: string, choice: ClaudeEngine | undefined): ClaudeEngine {
    const entry = this.runtime.findInstance(instance);
    return resolveEngine(enginesOf(entry.status), choice, entry.instance.engine);
  }

  /** Why nothing starts with that engine now; null when it can. */
  refusal(instance: string, choice: ClaudeEngine | undefined): ApiError | null {
    const entry = this.runtime.findInstance(instance);
    // A test that says nothing of sign-ins starts conversations in any account.
    if (!entry.status.engines && !this.runtime.options.live) return null;
    const engines = enginesOf(entry.status);
    const engine = resolveEngine(engines, choice, entry.instance.engine);
    const need = needOf(engines, engine);
    if (!need) return null;
    const { email } = engines[engine];
    return apiError(REFUSALS[need.kind], 'the engine cannot work yet', {
      engine,
      ...(email ? { email } : {}),
    });
  }

  // ── Controls for development and tests ──

  play(slot: number, which: MockEngineCase): void {
    const entry = this.runtime.state.instances.find((each) => each.instance.slot === slot);
    if (!entry) return;
    this.put(entry, structuredClone(CASES[which]));
    const { id } = entry.instance;
    const offer = OFFERS[which];
    this.ask(id, offer && { instance: id, ...offer });
  }

  /** How authorizations go from now on. */
  authorizationEnds(end: MockAuthorizationEnd): void {
    this.next = end;
  }

  // ── Asking about a sign-in of Claude Desktop's ──

  private asked(instance: string): EngineOffer | undefined {
    return this.runtime.state.engineOffers.find((offer) => offer.instance === instance);
  }

  /** What the account's people are asked from now on: without an offer, nothing any more. */
  private ask(instance: string, offer?: EngineOffer): void {
    if (!offer && !this.asked(instance)) return;
    const { state } = this.runtime;
    state.engineOffers = offer
      ? upsertBy(state.engineOffers, offer, (each) => each.instance)
      : removeBy(state.engineOffers, instance, (each) => each.instance);
    this.runtime.emit({
      event: 'engine.offer',
      data: { instance, ...(offer ? { offer: structuredClone(offer) } : {}) },
    });
  }

  // ── Authorizing ──

  private authorize(reference: string, engine: ClaudeEngine, isSso = false): EngineAuthorization {
    const entry = this.runtime.findInstance(reference);
    const instance = entry.instance.id;
    const engines = enginesOf(entry.status);
    if (engine === 'desktop' && engines.desktop.state === 'signed_out') {
      throw new DaemonError(
        apiError('engine_signed_out', 'nobody is signed in to Claude Desktop', { engine }),
      );
    }
    for (const other of this.runtime.state.authorizations) {
      if (other.instance === instance && !isOver(other.state)) {
        this.move(other, { kind: 'cancelled' });
      }
    }
    const { email } = engines[engine];
    const authorization: EngineAuthorization = {
      id: crypto.randomUUID().replaceAll('-', ''),
      instance,
      engine,
      ...(email ? { email } : {}),
      ...(isSso ? { isSso } : {}),
      state: { kind: 'starting' },
      startedAt: this.runtime.timestamp(),
    };
    this.runtime.state.authorizations.push(authorization);
    this.move(authorization, { kind: 'starting' });
    // Starting it ends the question, whatever comes of it; the CLI's only one that names nobody.
    if (engine === 'desktop' || this.asked(instance)?.engine === 'cli') this.ask(instance);
    void this.deps.startAccount(instance).then((isUp) => {
      if (isOver(authorization.state)) return;
      if (!isUp) {
        this.move(authorization, {
          kind: 'failed',
          error: apiError('instance_not_running', 'the account did not start'),
        });
        return;
      }
      if (this.next !== 'installs' && this.next !== 'installFails') {
        this.later(900, () => this.wait(authorization));
        return;
      }
      this.move(authorization, { kind: 'starting', isPreparingBrowser: true });
      this.later(5000, () => {
        if (isOver(authorization.state)) return;
        if (this.next === 'installFails') {
          this.move(authorization, { kind: 'failed', error: CHROME_NOT_INSTALLED });
        } else this.wait(authorization);
      });
    });
    return structuredClone(authorization);
  }

  private wait(authorization: EngineAuthorization): void {
    if (isOver(authorization.state)) return;
    const page = this.runtime.signInPage(PAGE);
    const request = {
      requestId: crypto.randomUUID(),
      instance: authorization.instance,
      url: page,
      createdAt: this.runtime.timestamp(),
    };
    this.runtime.state.logins.push(request);
    this.runtime.emit({ event: 'login.requested', data: request });
    this.move(authorization, {
      kind: 'waiting',
      request: request.requestId,
      ...(page === PAGE ? {} : { isAutomatic: true }),
    });
    if (this.next === 'expired') this.later(2500, () => this.end(authorization, 'expired'));
    else if (page !== PAGE) this.later(2500, () => this.finishByItself(authorization));
  }

  /** The page signs in inside the account's Linux: the person agrees there, with no code. */
  private finishByItself(authorization: EngineAuthorization): void {
    if (authorization.state.kind !== 'waiting') return;
    this.move(authorization, { kind: 'checking' });
    this.later(1100, () => {
      if (authorization.state.kind !== 'checking') return;
      // No code, so none to refuse.
      this.end(authorization, this.next === 'codeRefused' ? 'done' : this.next);
    });
  }

  private submit(id: string, code: string): EngineAuthorization {
    const authorization = this.find(id);
    if (authorization.state.kind !== 'waiting') {
      throw new DaemonError(apiError('conflict', 'it does not wait for a code'));
    }
    const text = code.trim();
    if (text === '' || [...text].length > MAX_CODE_CHARS) {
      throw new DaemonError(apiError('invalid_request', 'not a code'));
    }
    const { request } = authorization.state;
    this.move(authorization, { kind: 'checking' });
    this.later(1100, () => {
      if (authorization.state.kind !== 'checking') return;
      if (this.next === 'codeRefused') {
        this.next = 'done';
        this.move(authorization, { kind: 'waiting', request, isCodeRefused: true });
        return;
      }
      this.end(authorization, this.next);
    });
    return structuredClone(authorization);
  }

  private end(authorization: EngineAuthorization, how: MockAuthorizationEnd): void {
    if (isOver(authorization.state)) return;
    const entry = this.runtime.findInstance(authorization.instance);
    const engines = enginesOf(entry.status);
    const isCli = authorization.engine === 'cli';
    // Whoever signs in to the CLI is its account; only Claude Desktop's is held against one.
    const isElse = isCli && how === 'wrongAccount';
    const email = isElse ? OTHER_EMAIL : (engines[authorization.engine].email ?? CLI_EMAIL);
    switch (isElse ? 'done' : how) {
      case 'wrongAccount':
        this.move(authorization, { kind: 'wrong_account', expected: email, got: OTHER_EMAIL });
        return;
      case 'failed':
        this.move(authorization, {
          kind: 'failed',
          error: apiError('proxy_timeout', 'the sign-in page did not answer', {
            proxy: 'Osaka Home',
          }),
        });
        return;
      case 'expired':
        this.move(authorization, { kind: 'expired' });
        return;
      default: {
        const next = isCli ? made(ready(email), engines.desktop) : made(engines.cli, ready(email));
        this.put(entry, next);
        this.move(authorization, { kind: 'done', email });
      }
    }
  }

  private find(id: string): EngineAuthorization {
    const found = this.runtime.state.authorizations.find((each) => each.id === id);
    if (!found) throw new DaemonError(apiError('not_found', 'no such authorization'));
    return found;
  }

  private move(authorization: EngineAuthorization, state: EngineAuthorizationState): void {
    if (authorization.state.kind === 'waiting' && state.kind !== 'waiting') {
      const { request } = authorization.state;
      const { logins } = this.runtime.state;
      if (logins.some((each) => each.requestId === request)) {
        this.runtime.state.logins = logins.filter((each) => each.requestId !== request);
        this.runtime.emit({
          event: 'login.finished',
          data: { requestId: request, instance: authorization.instance, outcome: 'dismissed' },
        });
      }
    }
    authorization.state = state;
    this.runtime.emit({ event: 'engine.authorization', data: structuredClone(authorization) });
  }

  private put(entry: MockInstance, engines: ClaudeEngines): void {
    this.runtime.setStatus(entry, statusOf(engines));
    noteEngines(crewOf(this.runtime), entry.instance.id, engines);
  }

  private later(milliseconds: number, task: () => void): void {
    this.runtime.schedule(this.runtime.options.live ? milliseconds : 20, task);
  }
}

function isOver({ kind }: EngineAuthorizationState): boolean {
  return kind !== 'starting' && kind !== 'waiting' && kind !== 'checking';
}
