import { screen, within } from '@testing-library/react';
import { expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { PeerPost } from './digest';
import { PeerCard } from './PeerCard';

const post = (patch: Partial<PeerPost>): PeerPost => ({
  kind: 'warning',
  by: 'member',
  name: '後端',
  task: 't00003',
  thread: 'h1abc',
  paths: [],
  text: '小心 token.rs',
  ...patch,
});

it('names who wrote by the daemon’s fixed names, the person’s own words as theirs', async () => {
  renderWithProviders(
    <PeerCard
      id="r1"
      project="p1"
      posts={[
        post({ kind: 'decision', by: 'lead', name: null }),
        post({ kind: 'question', by: 'you', name: null }),
        post({}),
      ]}
    />,
  );
  expect(await screen.findByRole('region', { name: '駕駛員在討論板決定了' })).toBeInTheDocument();
  expect(screen.getByRole('region', { name: '你在討論板問它' })).toBeInTheDocument();
  expect(screen.getByRole('region', { name: '後端在討論板提醒你' })).toBeInTheDocument();
});

it('says Claude Manager’s own note in the person’s language, with its English a press away', async () => {
  const text =
    "“登入失敗次數限制” (t00006) was merged into the goal's branch cm/o1role, changing src/auth/limits.rs, which you change too. Merge cm/o1role into your branch before you report.";
  const { user } = renderWithProviders(
    <PeerCard
      id="r2"
      project="p1"
      posts={[post({ kind: 'system', by: 'system', name: null, text })]}
    />,
  );
  const card = await screen.findByRole('region', { name: '討論板的系統提醒' });
  expect(card).not.toHaveTextContent('was merged');
  await user.click(within(card).getByRole('button', { name: /原文/ }));
  expect(card).toHaveTextContent("was merged into the goal's branch");
});
