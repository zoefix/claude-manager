import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewInboxKind, TeamMemberName } from '@/ipc/types';
import { inboxWords } from './inboxWords';

const t = i18n.t.bind(i18n);

const CLAUDE: TeamMemberName = { worker: { account: '1' }, name: 'Work' };
const CODEX: TeamMemberName = { worker: { codex: '1' }, name: 'Work · Codex' };
const PROGRAM: TeamMemberName = { worker: { agent: 'a1' }, name: 'Codex' };

const said = (kind: CrewInboxKind, worker?: TeamMemberName) =>
  inboxWords(t, { kind, ...(worker ? { worker } : {}) });

describe('what the digest says waits for the person', () => {
  afterEach(() => i18n.changeLanguage('zh-TW'));

  it.each<[CrewInboxKind, string, string, string, string]>([
    [
      'sign_in',
      'Work 的 Claude 需要重新登入',
      'Work 的 Codex 需要重新登入',
      'Codex 需要重新登入',
      '有位成員需要重新登入',
    ],
    [
      'authorize',
      'Work 的 Claude 需要你授權一次',
      'Work 的 Codex 需要你授權一次',
      'Codex 需要你授權一次',
      '有位成員需要你授權一次',
    ],
    [
      'org_settings',
      'Work 的 Claude 載入不了組織要求的設定',
      'Work 的 Codex 載入不了組織要求的設定',
      'Codex 載入不了組織要求的設定',
      '有位成員載入不了組織要求的設定',
    ],
  ])('says of %s which of an account’s two it is', (kind, claude, codex, program, nobody) => {
    expect(said(kind, CLAUDE)).toBe(claude);
    expect(said(kind, CODEX)).toBe(codex);
    expect(said(kind, PROGRAM)).toBe(program);
    expect(said(kind)).toBe(nobody);
  });

  it.each(['zh-CN', 'ja', 'en'])('and so in %s', async (language) => {
    await i18n.changeLanguage(language);
    for (const kind of ['sign_in', 'authorize', 'org_settings'] as const) {
      expect(said(kind, CLAUDE).split('Claude')).toHaveLength(2);
      expect(said(kind, CODEX).split('Codex')).toHaveLength(2);
      expect(said(kind, CODEX)).not.toMatch(/·|[{}]/);
    }
  });
});
