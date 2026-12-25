import { act, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { exchanges, multi, question, single } from './testing/notices';
import {
  answersIn,
  button,
  enter,
  field,
  onCards,
  open,
  pass,
  press,
  settle,
  tap,
  type,
} from './testing/page';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const box = (name: RegExp) => screen.getByRole('checkbox', { name });

describe('a question', () => {
  it('is answered with one press, which can be taken back for three seconds', async () => {
    const { shell } = await open([question('q', single)]);
    await press(/SQLite/);
    expect(onCards().getByText('3 秒後送出')).toBeInTheDocument();
    expect(button(/SQLite/)).toHaveAttribute('aria-pressed', 'true');
    expect(button(/Postgres/)).toHaveAttribute('aria-pressed', 'false');
    await pass(2000);
    await press('撤回');
    await pass(10_000);
    expect(shell.calls).toEqual([]);

    await press(/SQLite/);
    await pass(2999);
    expect(shell.calls).toEqual([]);
    await pass(1);
    await pass(0);
    expect(answersIn(shell)).toEqual([{ kind: 'question', answers: [{ labels: ['SQLite'] }] }]);
    expect(onCards().getByText('已回答')).toBeInTheDocument();
    await pass(2000);
    expect(screen.queryByRole('article')).toBeNull();
  });

  it('takes another option at once when the first was a slip', async () => {
    const { shell } = await open([question('q', single)]);
    await press(/SQLite/);
    await press(/Postgres/);
    await pass(2900);
    expect(shell.calls).toEqual([]);
    await pass(200);
    expect(answersIn(shell)).toEqual([{ kind: 'question', answers: [{ labels: ['Postgres'] }] }]);
  });

  it('shows whole however long it is, and what its options say with it', async () => {
    const text = `${'問'.repeat(599)}？`;
    const description = `${'說'.repeat(1999)}。`;
    await open([question('q', { ...single, text, options: [{ label: 'SQLite', description }] })]);
    expect(screen.getByRole('heading', { name: text })).toBeInTheDocument();
    expect(onCards().getByText(description)).toBeInTheDocument();
  });

  it('leaves its answer to nothing that takes its place', async () => {
    const { shell } = await open([question('q', single)]);
    await press(/SQLite/);
    act(() => shell.give([question('q', { ...single, text: 'Which port?' })]));
    await pass(10_000);
    expect(shell.calls).toEqual([]);
    expect(screen.getByRole('heading', { name: 'Which port?' })).toBeInTheDocument();
  });

  it('marks what is suggested and picks nothing for the person', async () => {
    await open([question('q', { ...single, isMulti: true })]);
    expect(onCards().getByText('建議')).toBeInTheDocument();
    for (const each of screen.getAllByRole('checkbox')) expect(each).not.toBeChecked();
    expect(button('確定')).toBeDisabled();
  });

  it('takes several, with words of one’s own', async () => {
    const { shell } = await open([question('q', multi)]);
    tap(box(/CSV/));
    type('自己寫答案', 'ODS');
    await settle();
    await press('確定');
    await pass(3000);
    expect(answersIn(shell)).toEqual([
      { kind: 'question', answers: [{ labels: ['CSV'], other: 'ODS' }] },
    ]);
  });

  it('asks one thing at a time and can go back', async () => {
    const { shell } = await open([question('q', single, multi)]);
    expect(onCards().getByText('1/2')).toBeInTheDocument();
    await press(/Postgres/);
    expect(onCards().getByText('2/2')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Which formats?' })).toBeInTheDocument();
    // What stands under the pointer now is another question's: nothing is picked by a second press.
    tap(box(/PDF/));
    expect(box(/PDF/)).not.toBeChecked();
    await settle();
    await press('上一題');
    expect(screen.getByRole('heading', { name: 'Which database?' })).toBeInTheDocument();
    await settle();
    await press('下一題');
    await settle();
    tap(box(/PDF/));
    await settle();
    await press('確定');
    await pass(3000);
    expect(answersIn(shell)).toEqual([
      { kind: 'question', answers: [{ labels: ['Postgres'] }, { labels: ['PDF'] }] },
    ]);
  });

  it('can be answered whole though its content shows only later', async () => {
    const asked = question('q', single, multi);
    const { shell } = await open([{ ...asked, body: { kind: 'hidden' }, answer: undefined }]);
    act(() => shell.give([asked]));
    await settle();
    expect(onCards().getByText('1/2')).toBeInTheDocument();
    await press(/Postgres/);
    await pass(5000);
    expect(shell.calls).toEqual([]);
    tap(box(/PDF/));
    await settle();
    await press('確定');
    await pass(3000);
    expect(answersIn(shell)).toEqual([
      { kind: 'question', answers: [{ labels: ['Postgres'] }, { labels: ['PDF'] }] },
    ]);
  });

  it('is read in the person’s language and answered in its own words where the daemon asks', async () => {
    const { shell } = await open([exchanges('e')]);
    expect(
      screen.getByRole('heading', { name: /^Claude 和 Codex 在「Login」裡已經來回 10 次/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('article', { name: /有問題問你：Claude 和 Codex/ }),
    ).toBeInTheDocument();
    expect(onCards().getByText('再讓它們來回 10 次')).toBeInTheDocument();
    await press(/^停在這裡/);
    expect(button(/^停在這裡/)).toHaveAttribute('aria-pressed', 'true');
    await press(/^繼續/);
    await pass(3000);
    expect(answersIn(shell)).toEqual([{ kind: 'question', answers: [{ labels: ['继续'] }] }]);
  });

  it('says that words typed beside an option stay behind', async () => {
    await open([question('q', single)]);
    type('自己寫答案', 'MySQL');
    await settle();
    await press(/SQLite/);
    expect(onCards().getByText('只送出選的這一項，你寫的字不會送')).toBeInTheDocument();
  });

  it('takes an answer of one’s own with Return', async () => {
    const { shell } = await open([question('q', single)]);
    enter('自己寫答案');
    type('自己寫答案', 'MySQL');
    fireEvent.keyDown(field('自己寫答案'), { key: 'Enter' });
    expect(field('自己寫答案')).toHaveValue('MySQL');
    await pass(3000);
    expect(answersIn(shell)).toEqual([
      { kind: 'question', answers: [{ labels: [], other: 'MySQL' }] },
    ]);
  });
});
