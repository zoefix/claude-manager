// How an account's Codex can stand in the preview, each by a name for `?codex=` and tests.
import { apiError } from '../../errors';
import type {
  ApiError,
  CodexSetup,
  CodexSignIn,
  CodexSignInStep,
  CodexSignInWay,
  CodexSigningIn,
  CodexStatus,
  Provider,
} from '../../types';

export const MOCK_CODEX_VERSION = '0.189.0';
export const MOCK_CODEX_EMAIL = 'dev@example.org';
export const MOCK_CODEX_CODE = 'WXYZ-1234';
export const MOCK_CODEX_CODE_PAGE = 'https://auth.example.com/codex/device';

/** `none`: the account has no Codex. */
export const MOCK_CODEX_CASES = [
  'none',
  'waiting',
  'installing',
  'installingUnmeasured',
  'installFailed',
  /** Installed, but its service does not start, by what `CHAT_FAILURES` calls it. */
  'settingsBroken',
  'serverFailed',
  /** The same, which a sign-in failed of. */
  'serverFailedSignIn',
  'unread',
  'signedOut',
  'startingSignIn',
  'preparingBrowser',
  'browserSignIn',
  'codeSignIn',
  'signInFailed',
  'signInExpired',
  'signedIn',
  'signedInKey',
  'signedInNoPlan',
  'ended',
  /** In an account that came in a copy: not started here yet, and since. */
  'leftBehindWaiting',
  'leftBehind',
  'unknown',
] as const;
export type MockCodexCase = (typeof MOCK_CODEX_CASES)[number];

/**
 * How the next sign-in goes: well, or one of the ways it does not. `installs` has the account's
 * Chrome installed first and then goes well; with `installFails` it cannot be. `codeRefused` is
 * an account whose ChatGPT does not let it sign in with a code. `waits`: nobody finishes it.
 */
export const MOCK_CODEX_SIGN_IN_ENDS = [
  'done',
  'installs',
  'installFails',
  'failed',
  'expired',
  'codeRefused',
  'waits',
] as const;
export type MockCodexSignInEnd = (typeof MOCK_CODEX_SIGN_IN_ENDS)[number];

/** Why a provider can't be taken out of an account. */
export const MOCK_REMOVAL_REFUSALS = [
  'only_provider',
  'conversations_running',
  'crew_member',
  'crew_lead',
] as const;
export type MockRemovalRefusal = (typeof MOCK_REMOVAL_REFUSALS)[number];
/** The goal it leads, for `crew_lead`. */
export const MOCK_GOAL_AT_HAND = '修好「登入」頁';

/** What a removal can fail of once nothing stands in its way. */
export const MOCK_REMOVAL_FAILURES: Readonly<Record<Provider, ApiError>> = {
  claude: apiError('claude_not_removed', "removing Claude from the account's Linux failed", {
    detail: 'dpkg was interrupted',
  }),
  codex: apiError('codex_not_removed', "removing Codex from the account's Linux failed", {
    detail: 'rm: cannot remove /home/claude/.codex/packages: Input/output error',
  }),
};

export const CODEX_NOT_DOWNLOADED: ApiError = apiError(
  'codex_not_installed',
  'Codex is not installed in this account',
  { detail: 'downloading Codex failed: connection reset by peer' },
);

export const signInFailed = (account: string): ApiError =>
  apiError('login_callback_failed', 'the token exchange failed with status 502', { account });

export const SIGN_IN_EXPIRED: ApiError = apiError(
  'codex_sign_in_timed_out',
  'nobody signed in to Codex in time',
);

export const CODE_REFUSED: ApiError = apiError(
  'codex_device_code_off',
  'device code login is not enabled for this Codex server',
);

/** Why no conversation with Codex opens, though it is installed and somebody is signed in. */
export const MOCK_CODEX_CHAT_FAILURES = ['serverFailed', 'settingsBroken'] as const;
export type MockCodexChatFailure = (typeof MOCK_CODEX_CHAT_FAILURES)[number];

/**
 * What is left of the conversations with Codex that nobody has open. `whole`: all of it, in the
 * copy on this computer too, which is read while Linux does not run. `cut`: how they began is not
 * in that copy; `unkept`: there is none. `archived`: Codex took them off its list since the app
 * read it; `missing`: it has them no more.
 */
export const MOCK_CODEX_PASTS = ['whole', 'cut', 'unkept', 'archived', 'missing'] as const;
export type MockCodexPast = (typeof MOCK_CODEX_PASTS)[number];

export const CHAT_FAILURES: Record<MockCodexChatFailure, ApiError> = {
  serverFailed: apiError('codex_server_failed', "the account's Codex service did not start", {
    detail: 'codex app-server exited with status 1',
  }),
  settingsBroken: apiError('codex_settings_broken', 'Codex refuses its settings file', {
    reason: 'failed to load configuration: /home/claude/.codex/config.toml:12:1: invalid transport',
  }),
};

const READY: CodexSetup = { kind: 'ready' };
const OUT: CodexSignIn = { kind: 'signedOut' };
const LEFT_BEHIND: CodexSignIn = { kind: 'leftBehind' };
export const SIGNED_IN: CodexSignIn = {
  kind: 'signedIn',
  email: MOCK_CODEX_EMAIL,
  plan: 'plus',
  isKey: false,
};

const ready = (signIn: CodexSignIn, signingIn?: CodexSigningIn): CodexStatus => ({
  setup: READY,
  version: MOCK_CODEX_VERSION,
  signIn,
  ...(signingIn ? { signingIn } : {}),
});

const under = (setup: CodexSetup): CodexStatus => ({ setup, signIn: { kind: 'unread' } });

const down = (which: MockCodexChatFailure, status: CodexStatus): CodexStatus => ({
  ...status,
  setup: { kind: 'failed', error: CHAT_FAILURES[which] },
});

/** What `case` is at `now` in an account of that name; null for one without Codex. */
export function codexCase(
  which: MockCodexCase,
  now: string,
  account = 'Personal',
): CodexStatus | null {
  const signing = (way: CodexSignInWay, step: CodexSignInStep): CodexStatus =>
    ready(OUT, { way, step, startedAt: now });
  switch (which) {
    case 'none':
      return null;
    case 'waiting':
      return under({ kind: 'waiting' });
    case 'installing':
      return under({ kind: 'installing', percent: 42 });
    case 'installingUnmeasured':
      return under({ kind: 'installing' });
    case 'installFailed':
      return under({ kind: 'failed', error: CODEX_NOT_DOWNLOADED });
    case 'settingsBroken':
      return down(which, ready(SIGNED_IN));
    case 'serverFailed':
      return down(which, ready({ kind: 'unread' }));
    case 'serverFailedSignIn': {
      const error = CHAT_FAILURES.serverFailed;
      return down('serverFailed', signing('browser', { kind: 'failed', error }));
    }
    case 'unread':
      return ready({ kind: 'unread' });
    case 'signedOut':
      return ready(OUT);
    case 'startingSignIn':
      return signing('browser', { kind: 'starting', isPreparingBrowser: false });
    case 'preparingBrowser':
      return signing('browser', { kind: 'starting', isPreparingBrowser: true });
    case 'browserSignIn':
      return signing('browser', { kind: 'waiting' });
    case 'codeSignIn':
      return signing('deviceCode', {
        kind: 'waiting',
        userCode: MOCK_CODEX_CODE,
        page: MOCK_CODEX_CODE_PAGE,
      });
    case 'signInFailed':
      return signing('browser', { kind: 'failed', error: signInFailed(account) });
    case 'signInExpired':
      return signing('browser', { kind: 'failed', error: SIGN_IN_EXPIRED });
    case 'signedIn':
      return ready(SIGNED_IN);
    case 'signedInKey':
      return ready({ kind: 'signedIn', isKey: true });
    case 'signedInNoPlan':
      return ready({ kind: 'signedIn', isKey: false });
    case 'ended':
      return ready({ kind: 'ended', email: MOCK_CODEX_EMAIL });
    case 'leftBehindWaiting':
      return { setup: { kind: 'waiting' }, signIn: LEFT_BEHIND };
    case 'leftBehind':
      return ready(LEFT_BEHIND);
    case 'unknown':
      return { setup: { kind: 'unknown' }, signIn: { kind: 'unknown' } };
  }
}
