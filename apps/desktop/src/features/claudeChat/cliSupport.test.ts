import { describe, expect, it } from 'vitest';
import { canBranchSessions, isSupportedCli } from './cliSupport';

describe('isSupportedCli', () => {
  it('accepts versions from the oldest tested one within the tested line', () => {
    expect(isSupportedCli('2.1.325')).toBe(true);
    expect(isSupportedCli('2.1.326')).toBe(true);
    expect(isSupportedCli('2.1.400')).toBe(true);
  });

  it('sends anything else to the terminal', () => {
    for (const version of ['2.1.324', '2.2.0', '3.0.0', '', 'garbage', null]) {
      expect(isSupportedCli(version), String(version)).toBe(false);
    }
  });
});

describe('canBranchSessions', () => {
  it('needs a version whose session files it was tried with', () => {
    expect(canBranchSessions('2.1.325 (Claude Code)')).toBe(true);
    expect(canBranchSessions('2.1.400')).toBe(true);
    expect(canBranchSessions('2.1.324')).toBe(false);
    expect(canBranchSessions('2.2.0')).toBe(false);
    expect(canBranchSessions(null)).toBe(false);
  });

  it('goes by no version where the agent makes the copy itself', () => {
    expect(canBranchSessions(null, 'codex')).toBe(true);
    expect(canBranchSessions(null, 'claude')).toBe(false);
    expect(canBranchSessions('2.1.400', 'claude')).toBe(true);
  });
});
