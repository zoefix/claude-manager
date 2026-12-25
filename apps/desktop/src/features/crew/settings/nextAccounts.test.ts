import { describe, expect, it } from 'vitest';
import type { CrewMember, TeamMemberRef } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { hasNextAccount, hasNextAccountSetting } from './nextAccounts';

const codex = (account: string): TeamMemberRef => ({ codex: account });

function card(worker: TeamMemberRef, more: Partial<CrewMember> = {}): CrewMember {
  return { id: 'm1', name: '前端', worker, workerName: 'Work', seats: 1, ...more } as CrewMember;
}

describe('an account with something to turn on', () => {
  it.each([
    [{}, false],
    [{ hasClaude: true }, false],
    [{ hasClaude: true, hasCodex: true }, true],
    [{ hasClaude: false, hasCodex: true }, true],
  ])('is one with Codex: %o', (account, has) => {
    expect(hasNextAccountSetting(account)).toBe(has);
  });
});

describe('another account to go on with', () => {
  const lead = { isLead: true };
  const verifier = { isVerifier: true };
  it.each<[string, CrewMember[], boolean]>([
    ['nobody', [], false],
    ['one Codex', [card(codex(ids.work))], false],
    ['two members', [card(codex(ids.work)), card(codex(ids.personal))], true],
    ['two pilots', [card(codex(ids.work), lead), card(codex(ids.personal), lead)], true],
    ['two verifiers', [card(codex(ids.work), verifier), card(codex(ids.personal), verifier)], true],
    ['two cards of one account', [card(codex(ids.work)), card(codex(ids.work))], false],
    ['a pilot and a member', [card(codex(ids.work), lead), card(codex(ids.personal))], false],
    [
      'a verifier and a member',
      [card(codex(ids.work), verifier), card(codex(ids.personal))],
      false,
    ],
    ['two Claudes', [card({ account: ids.work }), card({ account: ids.personal })], false],
    ['a Codex and a Claude', [card(codex(ids.work)), card({ account: ids.personal })], false],
    ['this computer’s Codex', [card(codex(ids.work)), card({ agent: 'a1cx' })], false],
    [
      'one that is held',
      [card(codex(ids.work)), card(codex(ids.personal), { isHeld: true })],
      false,
    ],
  ])('in a lineup of %s', (_, cards, has) => {
    expect(hasNextAccount(cards)).toBe(has);
  });
});
