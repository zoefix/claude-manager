import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { CrewQuestion, CrewQuestionKind, Language } from '@/ipc/types';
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

describe('what an account’s Codex asks', () => {
  function asked(kind: CrewQuestionKind, language: Language = 'zh-TW') {
    renderWithProviders(
      <QuestionCard
        question={{ ...QUESTION, kind, text: '測試要先跑哪一邊？', options: ['後端'] }}
        worker={{ codex: 'a1' }}
        isAnswering
        isPending={false}
        onAnswer={vi.fn()}
        onStepIn={vi.fn()}
        onShowTerminal={vi.fn()}
      />,
      { language },
    );
    return screen.findByRole('region');
  }

  // A daemon that does not know better may still call it a terminal's.
  it.each(['question', 'terminal'] as const)(
    'is answered on its card in the conversation, never in a terminal (%s)',
    async (kind) => {
      const region = await asked(kind);
      expect(within(region).getByRole('heading').textContent).toBe('在對話裡問了一件事，等你回答');
      expect(within(region).getByText('用上面的卡片回答。')).toBeInTheDocument();
      expect(within(region).getByText('測試要先跑哪一邊？')).toBeInTheDocument();
      expect(region).not.toHaveTextContent('終端機');
      expect(within(region).queryByRole('button')).toBeNull();
    },
  );

  it.each<[Language, string, string]>([
    ['zh-CN', '在对话里问了一件事，等你回答', '用上面的卡片回答。'],
    ['en', 'Waiting for your answer in the conversation', 'Answer it with the card above.'],
    ['ja', '会話の中で質問しました。回答を待っています', '上のカードで回答してください。'],
  ])('says so in %s too', async (language, title, how) => {
    const region = await asked('question', language);
    expect(within(region).getByRole('heading').textContent).toBe(title);
    expect(within(region).getByText(how)).toBeInTheDocument();
  });
});
