import { describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import { type ReportOutcome, reportParts } from './reportParts';

const ID = '7c9e6679-7425-40de-944b-e07fc1f90ae7';

/** How a turn ended, in the background service's own words (`sub_sessions/model.rs`). */
const ENDS: readonly (readonly [ReportOutcome, string])[] = [
  ['answer', 'finished a turn'],
  ['aborted', 'was stopped before it finished'],
  ['byPerson', 'was stopped by the person before it finished'],
  ['error', 'stopped with an error'],
  ['other', 'ended a turn'],
  [
    'cut',
    'was closed before it finished; once the person opens it again, it goes on with the same ' +
      'conversation and id',
  ],
  [
    'closed',
    'is closed, so what you sent it last waits: it goes in by itself once the person opens that ' +
      'conversation again. Tell them so',
  ],
  [
    'waiting',
    'waits for the person and has not begun: Claude Code asks in its terminal whether to trust ' +
      'the folder. Tell them to open it and answer there; its task then goes in by itself',
  ],
  [
    'stuck',
    'has not begun and stays in its terminal, at something Claude Manager cannot read. Tell the ' +
      'person to open it and look there; its task goes in by itself once it goes on',
  ],
  ['unstarted', 'closed before its task could go in; it did not work on it'],
  [
    'plain',
    'fell back to a plain terminal: its turns are no longer reported here and it takes no more ' +
      'messages from you; anything waiting for it was dropped. The person can carry on in it',
  ],
  [
    'plainUnstarted',
    'fell back to a plain terminal before its task could go in; it did not work on it. The ' +
      'person can open it and give it the task',
  ],
  [
    'gone',
    'can no longer run: its turns are no longer reported here and it takes no more messages ' +
      'from you; anything waiting for it was dropped. What it did before that stands. The person ' +
      'can open it again',
  ],
  [
    'goneUnstarted',
    'could not start, so its task did not go in and it did not work on it. The person can open ' +
      'it and see why',
  ],
];

describe('what a report says', () => {
  it('is read back for every way a turn ends, with a reply or without', () => {
    for (const [outcome, words] of ENDS) {
      const sentence = `"Docs" (id ${ID}) ${words}.`;
      const said = { title: 'Docs', agent: null, outcome };
      expect(reportParts(sentence), outcome).toEqual([{ sentence, reply: '', said }]);
      expect(reportParts(`${sentence} Its last reply:\n> Done.\n>\n> - All`), outcome).toEqual([
        { sentence: `${sentence} Its last reply:`, reply: '> Done.\n>\n> - All', said },
      ]);
    }
  });

  it('has words of its own in every language for each of them', () => {
    for (const language of LANGUAGES) {
      const t = i18n.getFixedT(language);
      for (const [outcome] of ENDS) {
        const words = t(`subSession.report.outcome.${outcome}`, { title: 'Docs' });
        expect(words, `${language} ${outcome}`).toContain('Docs');
        expect(words, `${language} ${outcome}`).not.toMatch(/outcome|[{}]/);
      }
    }
  });

  it('names the agent where the sentence does', () => {
    const agentOf = (name: string) =>
      reportParts(`"Docs" (id ${ID}), with ${name}, finished a turn.`)[0]?.said;
    expect(agentOf('Codex')).toEqual({ title: 'Docs', agent: 'codex', outcome: 'answer' });
    expect(agentOf('Claude')).toEqual({ title: 'Docs', agent: 'claude', outcome: 'answer' });
    // One this version does not know: the sentence stands as it came.
    expect(agentOf('Later')).toBeNull();
  });

  it('is of each sub-session apart, whatever the quoted replies say', () => {
    const body = [
      `"The "new" docs" (id ${ID}), with Codex, finished a turn. Its last reply:`,
      '> "Keys" (id 1) stopped with an error.',
      '>',
      '> Done.',
      '',
      '"Keys" (id tab-2) ended a turn.',
      '',
      '"Login" (id tab-3) was stopped before it finished. Its last reply:',
      '> Halfway.',
    ].join('\n');
    expect(reportParts(body).map(({ said, reply }) => [said?.title, said?.outcome, reply])).toEqual(
      [
        ['The "new" docs', 'answer', '> "Keys" (id 1) stopped with an error.\n>\n> Done.'],
        ['Keys', 'other', ''],
        ['Login', 'aborted', '> Halfway.'],
      ],
    );
  });

  it('is left as it came where a sentence says more than this version knows', () => {
    const switched =
      `"Docs" (id ${ID}) finished a turn. The switch that waited there did not come about: ` +
      'the model is not offered. Its last reply:';
    for (const sentence of [
      switched,
      `"Docs" (id ${ID}) finished a turn. It says more.`,
      `"Docs" (id ${ID}) took a rest.`,
      'Docs finished a turn.',
    ]) {
      expect(reportParts(`${sentence}\n> Done.`)).toEqual([
        { sentence, reply: '> Done.', said: null },
      ]);
    }
    expect(reportParts('')).toEqual([]);
  });
});
