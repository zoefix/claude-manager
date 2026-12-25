import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { Provider } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ConversationNode } from '../sidebarTree';
import { BulkDialogs } from './BulkDialogs';
import { ASK_ABOVE, type Candidate } from './bulkRules';
import type { ProjectBulk } from './useProjectBulk';

function candidate(provider: Provider, index: number): Candidate {
  const session = `session-${index}`;
  const node: ConversationNode = {
    kind: 'conversation',
    key: session,
    session,
    tab: null,
    indexed: null,
    provider,
    project: '/app',
    projectPath: '/app',
    isLinuxOnly: false,
    children: [],
  };
  return { node, session };
}

/** The question before as many as it takes to be asked open: the first `codex` with Codex. */
function ask(codex: number) {
  const candidates = Array.from({ length: ASK_ABOVE + 1 }, (_, index) =>
    candidate(index < codex ? 'codex' : 'claude', index),
  );
  const bulk: ProjectBulk = {
    countsOf: vi.fn(),
    run: null,
    openAll: vi.fn(),
    closeAll: vi.fn(),
    closeOthers: vi.fn(),
    stop: vi.fn(),
    opening: {
      project: '/app',
      name: 'app',
      candidates,
      plan: { free: candidates, elsewhere: [] },
      facts: { needsStart: false, isBesideDesktop: false },
    },
    answerOpen: vi.fn(),
    closing: null,
    answerClose: vi.fn(),
  };
  return renderWithProviders(
    <BulkDialogs view={sampleInstance('work')} bulk={bulk} titleOf={(key) => key} />,
  );
}

describe('what many conversations take once open', () => {
  it.each([
    [
      'a program each with Claude',
      0,
      '每段對話都會執行一個 Claude Code 程式，佔用一些記憶體。它們會一段接一段開啟，中途可以停下。',
    ],
    [
      'said of those with Claude alone among others',
      2,
      '每段和 Claude 的對話都會執行一個 Claude Code 程式，佔用一些記憶體。對話會一段接一段開啟，中途可以停下。',
    ],
    ['nothing of the kind with Codex', ASK_ABOVE + 1, '對話會一段接一段開啟，中途可以停下。'],
  ])('is %s', async (_, codex, words) => {
    const { unmount } = ask(codex);
    const asked = await screen.findByRole('alertdialog', { name: '要開啟 6 段對話嗎？' });
    expect(asked).toHaveAccessibleDescription(words);
    unmount();
  });
});
