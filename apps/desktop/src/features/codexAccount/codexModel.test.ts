import { describe, expect, it } from 'vitest';
import {
  codexCase,
  MOCK_CODEX_CASES,
  MOCK_CODEX_VERSION,
  type MockCodexCase,
} from '@/ipc/mock/codex/cases';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { type CodexStage, codexStage, codexStatusOf, hasClaude } from './codexModel';
import { planName } from './codexText';

/** Personal, which no company manages, with its Codex in a case. */
function personal(which: MockCodexCase): InstanceView {
  const view = sampleInstance('personal');
  const codex = codexCase(which, view.status.since) ?? undefined;
  return {
    ...view,
    instance: { ...view.instance, ...(codex ? { hasClaude: true, hasCodex: true } : {}) },
    status: { ...view.status, codex },
  };
}

const STAGES: Record<MockCodexCase, CodexStage> = {
  none: 'none',
  waiting: 'waiting',
  installing: 'installing',
  installingUnmeasured: 'installing',
  installFailed: 'failed',
  settingsBroken: 'down',
  serverFailed: 'down',
  serverFailedSignIn: 'down',
  unread: 'unsure',
  signedOut: 'signedOut',
  startingSignIn: 'signedOut',
  preparingBrowser: 'signedOut',
  browserSignIn: 'signedOut',
  codeSignIn: 'signedOut',
  signInFailed: 'signedOut',
  signInExpired: 'signedOut',
  signedIn: 'signedIn',
  signedInKey: 'signedIn',
  signedInNoPlan: 'signedIn',
  ended: 'ended',
  leftBehindWaiting: 'waiting',
  leftBehind: 'leftBehind',
  unknown: 'unsure',
};

describe('how an account’s Codex stands', () => {
  it.each(MOCK_CODEX_CASES)('%s', (which) => {
    expect(codexStage(personal(which))).toBe(STAGES[which]);
  });

  it('is not installed where a later installation failed, though a version is still named', () => {
    const view = personal('installFailed');
    const codex = { ...codexStatusOf(view), version: MOCK_CODEX_VERSION };
    expect(codexStage({ ...view, status: { ...view.status, codex } })).toBe('failed');
  });

  it('is Claude alone for an account from before there was a choice', () => {
    const view = sampleInstance('personal');
    expect(view.instance.hasClaude).toBeUndefined();
    expect(hasClaude(view)).toBe(true);
    expect(codexStage(view)).toBe('none');
  });

  it('is not known for one that has it and was not looked at yet', () => {
    const view = personal('signedIn');
    const unseen = { ...view, status: { ...view.status, codex: undefined } };
    expect(codexStage(unseen)).toBe('unsure');
    expect(codexStatusOf(unseen).signingIn).toBeUndefined();
  });
});

describe('an account a company manages', () => {
  const view = personal('none');
  const seat = { ...view, status: { ...view.status, monitored: true } };

  it.each([
    ['its proxy', { ...view, managed: true }],
    ['its seat', seat],
    ['its Claude Desktop’s seat', { ...view, status: { ...view.status, desktopMonitored: true } }],
  ])('can add Codex like any other, by %s', (_by, managed) => {
    expect(codexStage(managed)).toBe('none');
  });
});

describe('the name of a plan', () => {
  it.each([
    ['plus', 'ChatGPT Plus'],
    ['prolite', 'ChatGPT Pro'],
    ['self_serve_business_usage_based', 'ChatGPT Business'],
    ['enterprise_cbp_usage_based', 'ChatGPT Enterprise'],
    ['edu_plus', 'ChatGPT Edu'],
  ])('of %s is %s', (plan, name) => {
    expect(planName(plan)).toBe(name);
  });

  it('is only ChatGPT’s where this app has none for it, never the word the service uses', () => {
    expect(planName('unknown')).toBe('ChatGPT');
    expect(planName('some_new_plan')).toBe('ChatGPT');
    expect(planName('toString')).toBe('ChatGPT');
  });
});
