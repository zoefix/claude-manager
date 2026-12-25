import { describe, expect, it } from 'vitest';
import { LANGUAGES, languageTag } from '@/i18n/language';
import type { DeskNotice, Language } from '@/ipc/types';
import { exchanges, OWN_LINES, question, single } from '../testing/notices';
import { readAs } from './asked';
import { lineOf } from './line';
import { words } from './words';

const SAID: Record<Language, readonly [string, string, string, string]> = {
  'zh-TW': [
    'Claude 和 Codex 在「Login」裡已經來回 10 次，中間沒有人說話，所以先停下來了。要讓它們繼續嗎？',
    '繼續',
    '再讓它們來回 10 次',
    '停在這裡',
  ],
  'zh-CN': [
    'Claude 和 Codex 在“Login”里已经来回 10 次，中间没有人说话，所以先停下来了。要让它们继续吗？',
    '继续',
    '再让它们来回 10 次',
    '停在这里',
  ],
  ja: [
    'Claude と Codex が「Login」で 10 回やり取りしました。その間だれも発言していないため、いったん止めています。このまま続けますか？',
    '続ける',
    'あと 10 回、やり取りを続けます',
    'ここで止める',
  ],
  en: [
    'Claude and Codex have gone back and forth 10 times in “Login” without anyone else saying a word, so they’ve paused. Let them go on?',
    'Go on',
    'Let them go back and forth 10 more times',
    'Stop here',
  ],
};
const HEAD: Record<Language, string> = {
  'zh-TW': '有問題問你：Claude 和 Codex 在「Login」裡',
  'zh-CN': '有问题问你：Claude 和 Codex 在“Login”里',
  ja: '質問があります：Claude と Codex が「Login」で',
  en: 'has a question: Claude and Codex have gone back and forth 10 times',
};

const line = (notice: DeskNotice, language: Language) =>
  lineOf(notice, { t: words.getFixedT(language), locale: languageTag(language), now: 0 }).words;

describe('the question the daemon asks by itself', () => {
  it.each(LANGUAGES)('is said in the person’s language: %s', (language) => {
    const { asked, goOn, goOnAbout, stopHere, stopHereAbout } = OWN_LINES;
    const read = readAs(exchanges('e'), words.getFixedT(language));
    const said = [asked, goOn, goOnAbout, stopHere].map(({ text }) => read(text));
    expect(said).toEqual(SAID[language]);
    expect(read(stopHereAbout.text)).not.toBe(stopHereAbout.text);
    expect(line(exchanges('e'), language).startsWith(HEAD[language])).toBe(true);
  });

  it('stands as it came where a code is new, or lacks what it is said with', () => {
    const { asked, goOn } = OWN_LINES;
    const lines = [
      { ...asked, params: { count: 10, from: 'claude', to: 'later', title: 'Login' } },
      { ...goOn, code: 'sub_session_later' },
    ];
    const notice = exchanges('e', lines);
    const read = readAs(notice, words.getFixedT('en'));
    expect([read(asked.text), read(goOn.text)]).toEqual([asked.text, goOn.text]);
    expect(line(notice, 'en')).toBe('brief of e');
  });

  it('is the only one: what an agent asks stands as it wrote it', () => {
    const { text } = OWN_LINES.goOn;
    const theirs = question('q', { ...single, text });
    expect(readAs(theirs, words.getFixedT('en'))(text)).toBe(text);
    expect(line(theirs, 'en')).toBe('brief of q');
  });

  it('leaves what a reminder says on the one line', () => {
    const more = { reminder: { kind: 'waited', minutes: 25 } } as const;
    expect(line(exchanges('e', undefined, more), 'en')).toBe('brief of e');
  });
});
