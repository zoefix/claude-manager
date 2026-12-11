import { screen, within } from '@testing-library/react';
import { expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { MessageRow } from './MessageRow';

const SPEC = `## 為什麼\n\n**登入頁**要改版，見 \`SignIn.tsx\`。\n\n${'- 一項\n'.repeat(20)}`;

function row(from: 'leader' | 'user') {
  return renderWithProviders(
    <MessageRow
      id="m1"
      name="後端"
      project="p1"
      message={{ kind: 'message', from, text: SPEC, images: [], delivery: null }}
    />,
  );
}

it('reads 駕駛員’s words as Markdown, folded until asked for whole', async () => {
  const { user, container } = row('leader');
  expect(await screen.findByRole('heading', { name: '為什麼' })).toBeInTheDocument();
  expect(screen.getByText('登入頁').tagName).toBe('STRONG');
  expect(container).not.toHaveTextContent('##');
  const bubble = container.querySelector('[data-folded]');
  expect(within(bubble as HTMLElement).getAllByRole('listitem')).toHaveLength(20);
  await user.click(screen.getByRole('button', { name: '顯示全部' }));
  expect(container.querySelector('[data-folded]')).toBeNull();
});

it('leaves the person’s words as they wrote them', async () => {
  const { container } = row('user');
  expect(await screen.findByText(/## 為什麼/)).toBeInTheDocument();
  expect(container.querySelector('strong')).toBeNull();
});

it('shows a teammate’s words from the board as whose they are, never as the person’s bubble', async () => {
  const { container } = renderWithProviders(
    <MessageRow
      id="m2"
      name="後端"
      project="p1"
      message={{
        kind: 'message',
        from: 'helper',
        text: [
          "[Crew board] Claude Manager brings you posts from the goal's board.",
          '',
          '<<<post p1a2b3c4d5e6-0f1e2d3c4b5a kind=warning from="前端" task=t00002 thread=h2warn paths="src/auth/token.rs">>>',
          '別動 token.rs',
          '<<<end p1a2b3c4d5e6-0f1e2d3c4b5a>>>',
        ].join('\n'),
        images: [],
        delivery: null,
      }}
    />,
  );
  expect(await screen.findByRole('region', { name: '前端在討論板提醒你' })).toBeInTheDocument();
  expect(screen.getByText('別動 token.rs')).toBeInTheDocument();
  expect(screen.getByText('src/auth/token.rs')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: '看討論' })).toBeInTheDocument();
  expect(container.querySelector('[data-from]')).toBeNull();
  expect(screen.queryByText(/駕駛員/)).toBeNull();
});

it('shows the answer a member was woken with as its teammate’s, with Claude Manager’s word', async () => {
  const { container } = renderWithProviders(
    <MessageRow
      id="m4"
      name="後端"
      project="p1"
      message={{
        kind: 'message',
        from: 'helper',
        text: [
          "[Crew board] Claude Manager brings you posts from the goal's board. Each post runs from its <<<post ID …>>> line to the <<<end ID>>> line with that very ID.",
          '',
          'The answer you waited for came, in board thread h1abc: go on with your task.',
          '',
          '<<<post p2b3c4d5e6f7-123456789abc kind=decision from="the person" thread=h1abc>>>',
          '用 403。',
          '<<<end p2b3c4d5e6f7-123456789abc>>>',
        ].join('\n'),
        images: [],
        delivery: null,
      }}
    />,
  );
  expect(await screen.findByRole('region', { name: '你在討論板決定了' })).toBeInTheDocument();
  expect(screen.getAllByRole('region')).toHaveLength(1);
  expect(screen.getByText('用 403。')).toBeInTheDocument();
  expect(container).toHaveTextContent('Claude Manager它等的回覆到了，接著做');
  expect(container).not.toHaveTextContent('go on with your task');
  expect(container.querySelector('[data-from]')).toBeNull();
});

it('shows the answer a member was woken with in an earlier version’s words the same way', async () => {
  const { container } = renderWithProviders(
    <MessageRow
      id="m3"
      name="後端"
      project="p1"
      message={{
        kind: 'message',
        from: 'leader',
        text: [
          'Claude Manager: the answer you waited for came, in board thread h1abc. Go on.',
          '',
          '<<<post p2b3c4d5e6f7-123456789abc kind=answer from="the pilot" thread=h1abc>>>',
          '用 403。',
          '<<<end p2b3c4d5e6f7-123456789abc>>>',
        ].join('\n'),
        images: [],
        delivery: null,
      }}
    />,
  );
  expect(await screen.findByRole('region', { name: '駕駛員在討論板回答你' })).toBeInTheDocument();
  expect(screen.getByText('用 403。')).toBeInTheDocument();
  expect(container).toHaveTextContent('Claude Manager它等的回覆到了，接著做');
  expect(container.querySelector('[data-from]')).toBeNull();
});
