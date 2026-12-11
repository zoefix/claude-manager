import { screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from '../chatModel';
import { BoardCallCard } from './BoardCallCard';

function board(input: object, output = ''): ToolItem {
  return {
    kind: 'tool',
    id: 'call-1',
    tool: 'mcp__crew__board',
    input,
    output,
    state: 'done',
  } as ToolItem;
}

it('shows a decision 駕駛員 pinned on the board with its words', async () => {
  renderWithProviders(
    <BoardCallCard
      tool={board({ op: 'post', kind: 'decision', to: ['all'], text: '一律用 403' })}
    />,
  );
  expect(await screen.findByText('在討論板決定了')).toBeInTheDocument();
  expect(screen.getByText('一律用 403')).toBeInTheDocument();
  expect(screen.getByText('全體')).toBeInTheDocument();
  // No tool's own name is ever shown.
  expect(screen.queryByText(/board|mcp__/)).toBeNull();
});

it('says whom a warning reached', async () => {
  renderWithProviders(
    <BoardCallCard
      tool={board(
        { op: 'post', kind: 'warning', text: 'API 改了' },
        JSON.stringify({ thread: 'h1abc', reached: [{ to: '前端' }, { to: '測試' }] }),
      )}
    />,
  );
  expect(await screen.findByText('在討論板提醒了 2 個任務')).toBeInTheDocument();
  expect(screen.getByText('前端')).toBeInTheDocument();
  expect(screen.getByText('測試')).toBeInTheDocument();
});
