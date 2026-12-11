import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { CrewQuestion } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { QuestionCard } from './QuestionCard';
import type { HeldMenu } from './useHeldMenu';

const QUESTION: CrewQuestion = {
  id: 'q1',
  text: 'Claude Code shows a menu of its own in its terminal and takes no message until it closes.',
  options: ['close the menu'],
  to: 'you',
  at: '2026-12-11T08:00:00Z',
  kind: 'terminal',
};

async function card(menu: HeldMenu | undefined, onShowTerminal = vi.fn()) {
  renderWithProviders(
    <QuestionCard
      question={QUESTION}
      isAnswering={false}
      isPending={false}
      onAnswer={vi.fn()}
      onStepIn={vi.fn()}
      onShowTerminal={onShowTerminal}
      menu={menu}
    />,
  );
  return screen.findByRole('region');
}

// X8DD9AT2.
describe('a menu of Claude Code’s own that holds the task', () => {
  it('shows its title and options, the one under the cursor marked, and closes with Esc only', async () => {
    const user = userEvent.setup();
    const close = vi.fn();
    const onShowTerminal = vi.fn();
    const region = await card(
      {
        prompt: {
          title: 'Select model',
          options: [
            { number: 1, text: 'Default (recommended)', isSelected: true },
            { number: 2, text: 'Haiku 5.5' },
          ],
        },
        isClosing: false,
        close,
      },
      onShowTerminal,
    );
    expect(within(region).getByRole('heading').textContent).toBe('終端機停在 Claude Code 的選單上');
    expect(within(region).getByText('Select model')).toBeTruthy();
    const options = within(region).getAllByRole('listitem');
    expect(options.map((option) => option.textContent)).toEqual([
      '❯1.Default (recommended)目前選取',
      '2.Haiku 5.5',
    ]);
    // The daemon's words for 駕駛員 are not repeated under it.
    expect(within(region).queryByText(QUESTION.text)).toBeNull();
    await user.click(within(region).getByRole('button', { name: '關閉選單' }));
    expect(close).toHaveBeenCalledOnce();
    await user.click(within(region).getByRole('button', { name: '看終端機' }));
    expect(onShowTerminal).toHaveBeenCalledOnce();
  });

  it('closes one it could not read as well', async () => {
    const user = userEvent.setup();
    const close = vi.fn();
    const region = await card({ prompt: null, isClosing: false, close });
    expect(within(region).queryByRole('list')).toBeNull();
    await user.click(within(region).getByRole('button', { name: '關閉選單' }));
    expect(close).toHaveBeenCalledOnce();
  });

  it('offers no closing where no menu holds the terminal', async () => {
    const region = await card(undefined);
    expect(within(region).getByRole('heading').textContent).toBe('在終端機裡等你回答');
    expect(within(region).queryByRole('button', { name: '關閉選單' })).toBeNull();
    expect(within(region).getByText(QUESTION.text)).toBeTruthy();
  });
});
