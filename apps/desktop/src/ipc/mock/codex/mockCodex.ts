// The accounts' Codex in the preview: adding it, its installation, signing in through the
// account's Chrome or with a code, signing out, and taking it out again. Their Claude is added and
// taken out by the same requests, so those are answered here for both.
import { providersOf } from '@/features/claudeChat/provider';
import { apiError, DaemonError } from '../../errors';
import type { Methods } from '../../methods';
import type {
  ApiError,
  CodexModels,
  CodexSetup,
  CodexSignIn,
  CodexSignInStep,
  CodexSignInWay,
  CodexStatus,
  InstanceStatus,
  InstanceView,
  Provider,
  RemoveProvider,
} from '../../types';
import type { MockClaudeProvider } from '../claudeProvider';
import type { MockInstance } from '../fixtures';
import { fromUrl, hasFlag } from '../fromUrl';
import type { MockRuntime } from '../runtime';
import { CHROME_NOT_INSTALLED } from '../signIns';
import {
  CHAT_FAILURES,
  CODE_REFUSED,
  CODEX_NOT_DOWNLOADED,
  codexCase,
  MOCK_CODEX_CASES,
  MOCK_CODEX_CHAT_FAILURES,
  MOCK_CODEX_CODE,
  MOCK_CODEX_CODE_PAGE,
  MOCK_CODEX_PASTS,
  MOCK_CODEX_SIGN_IN_ENDS,
  MOCK_CODEX_VERSION,
  MOCK_GOAL_AT_HAND,
  MOCK_REMOVAL_FAILURES,
  MOCK_REMOVAL_REFUSALS,
  type MockCodexCase,
  type MockCodexChatFailure,
  type MockCodexPast,
  type MockCodexSignInEnd,
  type MockRemovalRefusal,
  SIGN_IN_EXPIRED,
  SIGNED_IN,
  signInFailed,
} from './cases';
import { MOCK_CODEX_MODELS } from './models';

/** What the installation has downloaded, a step at a time. */
const INSTALL_STEPS = [4, 18, 37, 61, 84, 100];
const READY: CodexSetup = { kind: 'ready' };
const UNREAD: CodexSignIn = { kind: 'unread' };
const OUT: CodexSignIn = { kind: 'signedOut' };

export interface CodexDeps {
  runtime: MockRuntime;
  claude: MockClaudeProvider;
  /** Starts the account unless it runs; why it did not come up, or null once it has. */
  startAccount(instance: string): Promise<ApiError | null>;
  /** Everything of an account's Codex was read anew, its quota too. */
  onRead?(instance: string): void;
}

interface ProviderPart {
  add(entry: MockInstance): void;
  remove(entry: MockInstance, deletesRecords: boolean): void;
}

type Handlers = Partial<{
  [M in Extract<
    keyof Methods,
    `codex.${string}` | 'instance.addProvider' | 'instance.removeProvider'
  >]: (params: Methods[M]['params']) => Methods[M]['result'] | Promise<Methods[M]['result']>;
}>;

export class MockCodex {
  /** What is left of the conversations nobody has open. */
  past: MockCodexPast;
  private readonly runtime: MockRuntime;
  private next: MockCodexSignInEnd = 'done';
  private failsInstall = false;
  private refusal: MockRemovalRefusal | 'fails' | null = null;
  private chatFailure: MockCodexChatFailure | null = null;
  /** Counts what an account's Codex was told to do: what was called off goes no further. */
  private readonly rounds = new Map<string, number>();
  /** Whose sign-in stayed in the account when its Codex was taken out. */
  private readonly kept = new Map<string, CodexSignIn>();
  /** What each account's Linux was last seen doing. */
  private readonly states = new Map<string, string>();

  constructor(private readonly deps: CodexDeps) {
    this.runtime = deps.runtime;
    // `?codex=codeSignIn` puts account 2 in a case from the start, `?codexAuth=expired` has
    // sign-ins go that way, `?codexRemoval=crew_member` refuses to take Codex or Claude out and
    // `?codexRemoval=fails` fails at it, `?codexChat=settingsBroken` lets no conversation with it
    // open, nor its service start again, `?codexPast=archived` says what is left of those nobody
    // has open, and `?codexAlone` leaves account 2 no Claude.
    const first = fromUrl('codex', MOCK_CODEX_CASES);
    const end = fromUrl('codexAuth', MOCK_CODEX_SIGN_IN_ENDS);
    if (end) this.next = end;
    this.refusal = fromUrl('codexRemoval', [...MOCK_REMOVAL_REFUSALS, 'fails']);
    this.chatFailure = fromUrl('codexChat', MOCK_CODEX_CHAT_FAILURES);
    this.past = fromUrl('codexPast', MOCK_CODEX_PASTS) ?? 'whole';
    if (first) this.runtime.schedule(0, () => this.play(2, first));
    if (hasFlag('codexAlone')) this.runtime.schedule(0, () => this.takeClaudeOut(2));
    for (const { instance, status } of this.runtime.state.instances) {
      this.states.set(instance.id, seenOf(status));
    }
    this.runtime.subscribe((event) => {
      if (event.event !== 'instance.status') return;
      const { instance, status } = event.data;
      const seen = seenOf(status);
      if (this.states.get(instance) === seen) return;
      this.states.set(instance, seen);
      const entry = this.runtime.state.instances.find((each) => each.instance.id === instance);
      if (entry) this.follow(entry);
    });
  }

  handlers(): Handlers {
    return {
      'instance.addProvider': ({ instance, provider }) => {
        const entry = this.runtime.findInstance(instance);
        this.parts[provider].add(entry);
        return this.runtime.view(entry);
      },
      'instance.removeProvider': (params) => this.remove(params),
      'codex.signIn': ({ instance, way }) => this.signIn(this.find(instance), way),
      'codex.openSignInPage': ({ instance }) => {
        const { id } = this.find(instance).instance;
        this.runtime.showChrome(id);
        return this.runtime.browserStatus(id);
      },
      'codex.cancelSignIn': ({ instance }) => {
        const entry = this.find(instance);
        this.begin(entry);
        this.put(entry, { signingIn: undefined });
        return null;
      },
      'codex.signOut': ({ instance }) => {
        const entry = this.find(instance);
        this.refuseStopped(entry);
        return this.put(entry, { signIn: OUT, signingIn: undefined });
      },
      'codex.refresh': ({ instance }) => {
        const entry = this.find(instance);
        this.refuseStopped(entry);
        const status = this.statusOf(entry);
        if (startFailure(status)) return this.startAgain(entry);
        this.deps.onRead?.(entry.instance.id);
        const isNews = status.setup.kind === 'ready' && status.signIn.kind === 'unread';
        return isNews ? this.put(entry, { signIn: OUT }) : status;
      },
      'codex.models': ({ instance }): CodexModels => {
        const entry = this.find(instance);
        const isRead = this.statusOf(entry).setup.kind === 'ready';
        return {
          instance: entry.instance.id,
          models: isRead ? structuredClone([...MOCK_CODEX_MODELS]) : [],
          ...(isRead
            ? { defaultModel: MOCK_CODEX_MODELS[0]?.id, readAt: this.runtime.timestamp() }
            : {}),
        };
      },
    };
  }

  /** Why a conversation with the account's Codex does not open now; null: it does. */
  chatRefusal(instance: string): ApiError | null {
    const status = this.statusOf(this.find(instance));
    const { setup, signIn } = status;
    const failure = startFailure(status);
    if (failure) return failure;
    if (setup.kind !== 'ready') return apiError('codex_not_installed', 'codex is not installed');
    if (['signedOut', 'ended', 'leftBehind'].includes(signIn.kind)) {
      return apiError('codex_signed_out', `the account's Codex is ${signIn.kind}`);
    }
    return this.chatFailure && CHAT_FAILURES[this.chatFailure];
  }

  // ── Controls for development and tests ──

  play(slot: number, which: MockCodexCase): void {
    const entry = this.runtime.state.instances.find((each) => each.instance.slot === slot);
    if (!entry) return;
    this.begin(entry);
    const status = codexCase(which, this.runtime.timestamp(), entry.instance.name);
    this.has(entry, status !== null);
    this.runtime.instanceChanged(entry);
    this.runtime.setStatus(entry, { codex: status ?? undefined });
  }

  /** The account is one with Codex alone. */
  takeClaudeOut(slot: number): void {
    const entry = this.runtime.state.instances.find((each) => each.instance.slot === slot);
    if (!entry) return;
    this.has(entry, true);
    this.deps.claude.remove(entry, true);
  }

  /** How sign-ins go from now on. */
  signInEnds(end: MockCodexSignInEnd): void {
    this.next = end;
  }

  /** The next installation fails. */
  failNextInstall(): void {
    this.failsInstall = true;
  }

  /**
   * What keeps conversations with a Codex that is signed in from opening, and its service from
   * starting when it is tried again; null: nothing.
   */
  failChats(failure: MockCodexChatFailure | null): void {
    this.chatFailure = failure;
  }

  /** What is left of the conversations with Codex that nobody has open, from now on. */
  pastIs(past: MockCodexPast): void {
    this.past = past;
  }

  /** Why neither can be taken out from now on, or that it fails; null: they can. */
  refuseRemoval(reason: MockRemovalRefusal | 'fails' | null): void {
    this.refusal = reason;
  }

  // ── Adding, installing and taking out ──

  /** How each comes into an account, and out of it again. */
  private readonly parts: Readonly<Record<Provider, ProviderPart>> = {
    claude: {
      add: (entry) => this.deps.claude.add(entry),
      remove: (entry, deletesRecords) => this.deps.claude.remove(entry, deletesRecords),
    },
    codex: {
      add: (entry) => this.add(entry),
      remove: (entry, deletesRecords) => this.takeOut(entry, deletesRecords),
    },
  };

  private add(entry: MockInstance): void {
    const failedBefore = entry.status.codex?.setup.kind === 'failed';
    if (entry.instance.hasCodex && !failedBefore) return;
    this.has(entry, true);
    entry.status = { ...entry.status, codex: { setup: { kind: 'waiting' }, signIn: UNREAD } };
    this.runtime.instanceChanged(entry);
    if (hasItsTurn(entry)) this.install(entry);
  }

  /** What waits for a start is installed once Linux runs; a stop calls off what was under way. */
  private follow(entry: MockInstance): void {
    const { codex } = entry.status;
    if (!codex) return;
    if (isRunning(entry)) {
      if (codex.setup.kind === 'waiting' && hasItsTurn(entry)) this.install(entry);
      return;
    }
    if (entry.status.state.kind === 'starting') return;
    if (codex.setup.kind === 'installing') {
      this.begin(entry);
      this.put(entry, { setup: { kind: 'waiting' } });
    }
    // The next start tries its service again.
    if (startFailure(codex)) this.put(entry, { setup: READY });
    if (codex.signingIn && codex.signingIn.step.kind !== 'failed') {
      this.begin(entry);
      this.put(entry, { signingIn: undefined });
    }
  }

  private install(entry: MockInstance): void {
    const round = this.begin(entry);
    const move = (setup: CodexSetup, more: Partial<CodexStatus> = {}) =>
      this.put(entry, { setup, ...more });
    const step = (index: number) => {
      if (!this.isCurrent(entry, round)) return;
      const percent = INSTALL_STEPS[index];
      if (percent === undefined) {
        // Nobody signed in since the copy was made: that is what Codex being signed out means here.
        const known = this.statusOf(entry).signIn;
        const isLeftBehind = known.kind === 'leftBehind';
        const signIn = isLeftBehind ? known : (this.kept.get(entry.instance.id) ?? OUT);
        move({ kind: 'ready' }, { version: MOCK_CODEX_VERSION, signIn });
        return;
      }
      if (index === 2 && this.failsInstall) {
        this.failsInstall = false;
        move({ kind: 'failed', error: CODEX_NOT_DOWNLOADED });
        return;
      }
      move({ kind: 'installing', percent });
      this.later(900, () => step(index + 1));
    };
    move({ kind: 'installing' });
    this.later(500, () => step(0));
  }

  /** Its service, which did not start, is tried once more. */
  private startAgain(entry: MockInstance): Promise<CodexStatus> {
    return new Promise((resolve) => {
      this.later(1500, () => {
        const error = this.chatFailure && CHAT_FAILURES[this.chatFailure];
        const { signIn } = this.statusOf(entry);
        const isNews = !error && signIn.kind === 'unread';
        resolve(
          this.put(entry, {
            setup: error ? { kind: 'failed', error } : READY,
            ...(isNews ? { signIn: OUT } : {}),
          }),
        );
      });
    });
  }

  private async remove({
    instance,
    provider,
    deletesRecords,
  }: RemoveProvider): Promise<InstanceView> {
    const entry = this.runtime.findInstance(instance);
    const has = providersOf(entry.instance);
    const isOnly = has.every((each) => each === provider);
    const reason = isOnly ? 'only_provider' : this.refusal;
    if (reason && reason !== 'fails') {
      const params: Record<string, string> = { reason };
      if (reason === 'crew_lead') params.goalTitle = MOCK_GOAL_AT_HAND;
      throw new DaemonError(apiError('invalid_request', `${provider} stays: ${reason}`, params));
    }
    if (!has.includes(provider)) return this.runtime.view(entry);
    // It is taken out inside the account's Linux, which goes on running then.
    const failure = await this.deps.startAccount(entry.instance.id);
    if (failure) throw new DaemonError(failure);
    if (reason) throw new DaemonError(MOCK_REMOVAL_FAILURES[provider]);
    this.parts[provider].remove(entry, deletesRecords ?? false);
    return this.runtime.view(entry);
  }

  private takeOut(entry: MockInstance, deletesRecords: boolean): void {
    this.begin(entry);
    const { signIn } = this.statusOf(entry);
    if (deletesRecords || signIn.kind === 'unread') this.kept.delete(entry.instance.id);
    else this.kept.set(entry.instance.id, signIn);
    this.has(entry, false);
    entry.status = { ...entry.status, codex: undefined };
    this.runtime.instanceChanged(entry);
  }

  // ── Signing in ──

  private signIn(entry: MockInstance, way: CodexSignInWay): CodexStatus {
    const round = this.begin(entry);
    const startedAt = this.runtime.timestamp();
    const move = (step: CodexSignInStep) => {
      if (this.isCurrent(entry, round)) this.put(entry, { signingIn: { way, step, startedAt } });
    };
    const fail = (error: ApiError) => move({ kind: 'failed', error });
    const wait = () => {
      if (!this.isCurrent(entry, round)) return;
      if (way === 'deviceCode' && this.next === 'codeRefused') {
        fail(CODE_REFUSED);
        return;
      }
      move(
        way === 'deviceCode'
          ? { kind: 'waiting', userCode: MOCK_CODEX_CODE, page: MOCK_CODEX_CODE_PAGE }
          : { kind: 'waiting' },
      );
      if (way === 'browser') this.runtime.showChrome(entry.instance.id);
      if (this.next === 'waits') return;
      this.later(way === 'browser' ? 4500 : 9000, () => {
        if (this.next === 'failed') fail(signInFailed(entry.instance.name));
        else if (this.next === 'expired') fail(SIGN_IN_EXPIRED);
        else if (this.isCurrent(entry, round)) {
          this.put(entry, { signIn: SIGNED_IN, signingIn: undefined });
        }
      });
    };
    move({ kind: 'starting', isPreparingBrowser: false });
    void this.deps.startAccount(entry.instance.id).then((failure) => {
      if (failure) {
        fail(failure);
        return;
      }
      if (this.next !== 'installs' && this.next !== 'installFails') {
        this.later(900, wait);
        return;
      }
      move({ kind: 'starting', isPreparingBrowser: true });
      this.later(5000, () => (this.next === 'installFails' ? fail(CHROME_NOT_INSTALLED) : wait()));
    });
    return this.statusOf(entry);
  }

  // ── Plumbing ──

  private owns(entry: MockInstance): boolean {
    return entry.instance.hasCodex === true;
  }

  private has(entry: MockInstance, hasCodex: boolean): void {
    entry.instance = { ...entry.instance, hasClaude: entry.instance.hasClaude ?? true, hasCodex };
  }

  private find(reference: string): MockInstance {
    const entry = this.runtime.findInstance(reference);
    if (!this.owns(entry)) {
      this.runtime.fail('provider_missing', 'the account does not have Codex', {
        provider: 'Codex',
      });
    }
    return entry;
  }

  private refuseStopped(entry: MockInstance): void {
    if (isRunning(entry)) return;
    this.runtime.fail('instance_not_running', 'the account is not running', {
      account: entry.instance.name,
    });
  }

  private statusOf(entry: MockInstance): CodexStatus {
    return structuredClone(entry.status.codex ?? { setup: { kind: 'waiting' }, signIn: UNREAD });
  }

  private put(entry: MockInstance, patch: Partial<CodexStatus>): CodexStatus {
    const codex = { ...this.statusOf(entry), ...patch };
    this.runtime.setStatus(entry, { codex });
    return structuredClone(codex);
  }

  /** Calls off what the account's Codex was doing, and starts afresh. */
  private begin(entry: MockInstance): number {
    const round = (this.rounds.get(entry.instance.id) ?? 0) + 1;
    this.rounds.set(entry.instance.id, round);
    return round;
  }

  private isCurrent(entry: MockInstance, round: number): boolean {
    return this.rounds.get(entry.instance.id) === round;
  }

  private later(milliseconds: number, task: () => void): void {
    this.runtime.schedule(this.runtime.options.live ? milliseconds : 20, task);
  }
}

const isRunning = (entry: MockInstance) => entry.status.state.kind === 'running';

/** Whether the account's own first-time setup goes on, which has the network to itself. */
const isBeingSetUp = ({ setup }: InstanceStatus) =>
  setup?.kind === 'pending' || setup?.kind === 'running';

const hasItsTurn = (entry: MockInstance) => isRunning(entry) && !isBeingSetUp(entry.status);

const seenOf = (status: InstanceStatus) =>
  `${status.state.kind}${isBeingSetUp(status) ? ', being set up' : ''}`;

/** Why its service did not start, though it is installed. */
const startFailure = ({ setup, version }: CodexStatus): ApiError | null =>
  setup.kind === 'failed' && version !== undefined ? setup.error : null;
