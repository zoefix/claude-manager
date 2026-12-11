import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { type Verification, withVerifier } from './fields';
import { skipWords, verifierWords, verifyStateWords } from './verifyWords';

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

const verification = (patch: Partial<Verification> = {}): Verification => ({
  state: 'pending',
  member: 'm6test',
  memberName: '測試',
  chosen: 'named',
  ...patch,
});

describe('a task’s verification', () => {
  it('says who verifies it, before and after it is done, and when it is the default', () => {
    expect(verifierWords(verification(), t)).toBe('做完後由「測試」驗證');
    expect(verifierWords(verification({ chosen: 'default' }), t)).toBe(
      '做完後由「測試」驗證（專案預設）',
    );
    expect(verifierWords(verification({ state: 'verifying' }), t)).toBe('由「測試」驗證');
    expect(verifierWords(verification({ state: 'skipped', skip: 'review' }), t)).toBeNull();
    expect(verifyStateWords(verification(), t)).toBeNull();
  });

  it('says how far it went, in the tone of each state', () => {
    expect(verifyStateWords(verification({ state: 'waiting' }), t)).toMatchObject({
      text: '等「測試」驗證',
      tone: 'plain',
    });
    expect(verifyStateWords(verification({ state: 'verifying' }), t)?.text).toBe('「測試」驗證中');
    expect(verifyStateWords(verification({ state: 'passed' }), t)).toMatchObject({
      text: '驗證通過',
      tone: 'ok',
    });
    expect(verifyStateWords(verification({ state: 'sent_back', round: 2 }), t)).toMatchObject({
      text: '退回修改，第 2／3 輪',
      tone: 'warn',
    });
    expect(verifyStateWords(verification({ state: 'with_lead', round: 3 }), t)).toMatchObject({
      text: '驗證交給駕駛員',
      detail: '退回 3 輪還沒通過，交給駕駛員決定',
    });
  });

  it('never counts past the rounds there are, and names a card that has no name', () => {
    expect(verifyStateWords(verification({ state: 'sent_back', round: 7 }), t)?.text).toBe(
      '退回修改，第 3／3 輪',
    );
    expect(
      verifyStateWords(verification({ state: 'waiting', memberName: undefined }), t)?.text,
    ).toBe('等「驗證員」驗證');
  });

  it('says when the verifier thinks as its author does', () => {
    expect(
      verifyStateWords(verification({ state: 'verifying', isSameFamily: true }), t)?.detail,
    ).toBe(
      '「測試」在獨立的 worktree 檢查它最新的提交\n驗證員和作者用同一個模型家族；換一個家族能抓到更多問題',
    );
  });

  it('says why a task is not verified', () => {
    expect(skipWords('declined', t)).toBe('不驗證：駕駛員指定不驗');
    expect(skipWords('no_branch', t)).toBe('不驗證：它沒有自己的分支');
    expect(skipWords(undefined, t)).toBe('不驗證');
  });
});

it('says a card is a verifier or not either way, as the daemon keeps a card’s own when unsaid', () => {
  const card = { name: '測試', worker: { account: 'a1' } };
  expect(withVerifier(card, true)).toEqual({ ...card, isVerifier: true });
  expect(withVerifier(withVerifier(card, true), false)).toEqual({ ...card, isVerifier: false });
});
