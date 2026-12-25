import { describe, expect, it } from 'vitest';
import { codexAlone, codexBeside, sampleInstance } from '@/test/fixtures';
import { saidInTest, usualProviders } from './testedFor';

const behind = (proxyId: string | null, view = sampleInstance('work')) => ({
  instance: { ...view.instance, proxyId },
});
const codexBehind = (proxyId: string | null) => behind(proxyId, codexAlone(sampleInstance('work')));
const bothBehind = (proxyId: string | null) => behind(proxyId, codexBeside(sampleInstance('work')));

describe('whom a proxy is tested for when nobody says', () => {
  it.each([
    [
      'the agents of the accounts that go through it',
      [behind('p1'), codexBehind('p2')],
      ['claude'],
    ],
    ['nobody that is only elsewhere', [codexBehind('p1'), behind('p2')], ['codex']],
    [
      'all of them, once each',
      [codexBehind('p1'), bothBehind('p1'), behind('p1')],
      ['claude', 'codex'],
    ],
    [
      'those of all accounts while none goes through it',
      [codexBehind('p2'), behind(null)],
      ['claude', 'codex'],
    ],
    ['Codex where no account has Claude', [codexBehind('p2'), codexBehind(null)], ['codex']],
    ['Claude before there is any account', [], ['claude']],
  ])('is for %s', (_, accounts, expected) => {
    expect(usualProviders('p1', accounts)).toEqual(expected);
  });

  it('is for those of all accounts while its settings are not saved', () => {
    expect(usualProviders(null, [codexBehind(null), behind('p1')])).toEqual(['claude', 'codex']);
    expect(usualProviders(null, [codexBehind(null), codexBehind('p1')])).toEqual(['codex']);
    expect(usualProviders(null, [])).toEqual(['claude']);
  });
});

describe('whom a test says it is for', () => {
  it('goes unsaid where the usual one is for the same', () => {
    expect(saidInTest(['claude'], 'p1', [behind('p1'), codexBehind('p2')])).toBeUndefined();
    expect(saidInTest(['codex', 'claude'], 'p1', [bothBehind('p1')])).toBeUndefined();
    expect(saidInTest(['claude'], null, [])).toBeUndefined();
  });

  it('is said where that is for somebody else, or for somebody more', () => {
    expect(saidInTest(['codex'], 'p1', [behind('p1')])).toEqual(['codex']);
    expect(saidInTest(['codex'], 'p1', [bothBehind('p1')])).toEqual(['codex']);
    expect(saidInTest(['claude', 'codex'], 'p1', [behind('p1')])).toEqual(['claude', 'codex']);
    expect(saidInTest(['codex'], 'p1', [])).toEqual(['codex']);
  });
});
