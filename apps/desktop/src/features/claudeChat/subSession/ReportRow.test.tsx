// What a report from sub-sessions shows: whose it is, how its turn ended in the person's language,
// and what it said last; the sentence its agent was told stays out of sight.
import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { textRanges } from '../find/useFindHighlights';
import { saidProvider } from '../provider';
import { ReportRow } from './ReportRow';
import { REPORT_HEAD } from './subSessionModel';
import { nameSubSession, useSubSessionStore } from './subSessionStore';

const DOCS = '7c9e6679-7425-40de-944b-e07fc1f90ae7';
const KEYS = '7c9e6679-7425-40de-944b-e07fc1f90ae8';
const ITEM = 'user-9';

const store = () => useTerminalStore.getState();
const tabWith = (provider: Provider, parent?: string, resume?: string) =>
  store().openTab(1, 'claude', '/Users/me/app', {
    chat: true,
    ...saidProvider(provider),
    ...(parent && { parent, isBackground: true }),
    ...(resume && { resume }),
  });

/** The report of `parts` in a conversation with `own`, once it is drawn. */
async function draw(own: Provider, ...parts: string[]) {
  const tab = tabWith(own);
  const text = [REPORT_HEAD, ...parts].join('\n\n');
  const view = renderWithProviders(
    <ReportRow tabId={tab} itemId={ITEM} text={text} onLink={vi.fn()} />,
  );
  await screen.findByText('子對話回報');
  const row = view.container.querySelector<HTMLElement>(`[data-item-id="${ITEM}"]`);
  if (!row) throw new Error('no report');
  return { ...view, tab, row };
}

/** What stands on the card for whoever looks at it. */
function shown(row: HTMLElement): string {
  const copy = row.cloneNode(true) as HTMLElement;
  for (const hidden of copy.querySelectorAll('.visually-hidden')) hidden.remove();
  return copy.textContent ?? '';
}

afterEach(() => {
  store().closeAll();
  useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
});

describe('a report from one sub-session', () => {
  it('shows whose it is and what it said, and none of what only its agent is told', async () => {
    const { row, tab } = await draw(
      'claude',
      `"Docs" (id ${DOCS}) finished a turn. Its last reply:\n> All done.`,
    );
    expect(shown(row)).toMatch(/^子對話回報Docs\s*All done\.\s*$/);
    // Its tab open, the way there stands where its name stood.
    act(() => nameSubSession(tabWith('claude', tab, DOCS), 'Docs'));
    expect(screen.getByRole('button', { name: '開啟 Docs' })).toBeInTheDocument();
    expect(shown(row)).toMatch(/^子對話回報Docs\s*All done\.\s*$/);
  });

  it.each([
    ['claude', 'Codex'],
    ['codex', 'Claude'],
  ] as const)('names its agent where that is another: to %s from %s', async (own, other) => {
    const { row, unmount } = await draw(
      own,
      `"Docs" (id ${DOCS}), with ${other}, finished a turn. Its last reply:\n> All done.`,
    );
    expect(screen.getByText(other)).toBeVisible();
    expect(shown(row)).toMatch(new RegExp(`^子對話回報${other}Docs`));
    unmount();
    const plain = await draw(own, `"Docs" (id ${DOCS}) finished a turn. Its last reply:\n> Ok.`);
    expect(shown(plain.row)).toMatch(/^子對話回報Docs/);
  });

  it('says how the turn ended where that is not plain from the reply', async () => {
    for (const [told, words] of [
      ['stopped with an error. Its last reply:\n> Halfway.', 'Docs 出錯停下了'],
      ['finished a turn.', 'Docs 做完了一輪'],
      [
        'can no longer run: its turns are no longer reported here. The person can open it again.',
        'Docs 不能再執行了，之後不會再回報到這裡。做過的都還在，你可以重新打開它',
      ],
    ] as const) {
      const { row, unmount } = await draw('claude', `"Docs" (id ${DOCS}) ${told}`);
      expect(shown(row)).toContain(words);
      expect(shown(row)).not.toMatch(/turn|error|person/);
      unmount();
    }
  });

  it('shows a sentence it cannot read whole as it came', async () => {
    const told =
      `"Docs" (id ${DOCS}) finished a turn. The switch that waited there did not come about: ` +
      'no such model.';
    const { row } = await draw('claude', `${told} Its last reply:\n> All done.`);
    expect(shown(row)).toContain(told);
    expect(shown(row)).toContain('All done.');
  });
});

describe('a report from several', () => {
  const PARTS = [
    `"Docs" (id ${DOCS}), with Codex, finished a turn. Its last reply:\n> Docs are done.`,
    `"Keys" (id ${KEYS}) was stopped before it finished.`,
  ];

  it('says of each in turn whose it is and how it ended', async () => {
    const { row } = await draw('claude', ...PARTS);
    expect(shown(row)).toMatch(
      /^子對話回報\s*Docs 做完了一輪 Codex\s*Docs are done\.\s*Keys 還沒做完就停下了\s*$/,
    );
  });

  it('is found by what it shows, each name once', async () => {
    const { row, tab } = await draw('claude', ...PARTS);
    act(() => nameSubSession(tabWith('codex', tab, DOCS), 'Docs'));
    const found = (query: string) => textRanges(row, ITEM, query).length;
    expect([found('docs'), found('keys'), found('stopped before')]).toEqual([2, 1, 0]);
  });
});
