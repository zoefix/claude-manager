import {
  claudeVersionProblem,
  compareClaudeVersions,
  parseClaudeVersion,
} from '@/lib/claudeVersion';
import { apiError } from '../errors';
import type { ApiError, ClaudeCodeStatus, ClaudeVersionChange } from '../types';
import type { MockInstance } from './fixtures';
import type { MockRuntime } from './runtime';

/** The newest Claude Code release the mock knows; a newer pinned one doesn't exist. */
export const MOCK_LATEST_CLAUDE_VERSION = '2.1.331';

/** A version to hold Claude Code to, refused as the daemon refuses it. */
function checkPinned(runtime: MockRuntime, input: string): string {
  const version = input.trim();
  const problem = claudeVersionProblem(version);
  if (problem?.kind === 'too_old') {
    runtime.fail(
      'claude_version_too_old',
      `Claude Code ${version} is older than ${problem.minimum}, the oldest Claude Manager supports`,
      { version, minimum: problem.minimum },
    );
  }
  if (problem) {
    runtime.fail('invalid_claude_version', 'a Claude Code version looks like 2.1.325', { version });
  }
  return version;
}

/** A new account's version: nothing, empty or `latest` follows the latest release. */
export function newClaudeVersion(runtime: MockRuntime, input?: string): string | undefined {
  const text = input?.trim() ?? '';
  if (text === '' || text.toLowerCase() === 'latest') return undefined;
  return checkPinned(runtime, text);
}

/** Following the latest leaves the field out, as the daemon does. */
export function nextClaudeVersion(
  runtime: MockRuntime,
  change: ClaudeVersionChange | null | undefined,
  current: string | undefined,
): string | undefined {
  if (!change) return current;
  return change.kind === 'latest' ? undefined : checkPinned(runtime, change.value);
}

/** What a start holds Claude Code to, before `claude --version` was read; nothing without it. */
export function claudeCodeAtStart(entry: MockInstance): ClaudeCodeStatus | undefined {
  if (entry.instance.hasClaude === false) return undefined;
  const pinned = entry.instance.claudeVersion;
  return pinned ? { pinned } : {};
}

/** Once installed, Linux runs the pinned version, or the latest. */
export function installedClaudeCode(status: ClaudeCodeStatus | undefined): ClaudeCodeStatus {
  return { ...status, version: status?.pinned ?? MOCK_LATEST_CLAUDE_VERSION };
}

/** Why a start can't install the pinned version: no release has that number. */
export function missingClaudeVersion(entry: MockInstance): ApiError | null {
  const pinned = entry.instance.hasClaude === false ? undefined : entry.instance.claudeVersion;
  const parts = pinned ? parseClaudeVersion(pinned) : null;
  const latest = parseClaudeVersion(MOCK_LATEST_CLAUDE_VERSION);
  if (!pinned || !parts || !latest || compareClaudeVersions(parts, latest) <= 0) return null;
  return apiError('claude_version_unavailable', `Claude Code ${pinned} is not a release`, {
    account: entry.instance.name,
    version: pinned,
  });
}
