import { screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SystemWords } from './SystemWords';

const MERGED =
  "“登入失敗次數限制” (t00006) was merged into the goal's branch cm/o1role, changing src/auth/limits.rs, which you change too. Merge cm/o1role into your branch before you report.";

it('says Claude Manager’s own note in the person’s language, with the English a press away', async () => {
  const { user, container } = renderWithProviders(<SystemWords text={MERGED} />);
  const original = await screen.findByRole('button', { name: /原文/ });
  expect(container).not.toHaveTextContent('was merged');
  expect(container).toHaveTextContent('登入失敗次數限制');
  await user.click(original);
  expect(container).toHaveTextContent("was merged into the goal's branch");
});

it('shows a note it does not know as it came', async () => {
  renderWithProviders(<SystemWords text="Something new from the daemon." />);
  expect(await screen.findByText('Something new from the daemon.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /原文/ })).toBeNull();
});
