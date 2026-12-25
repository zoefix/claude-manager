// What the row under the message box does where it is short of room, with each agent.
import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { MOCK_CODEX_MODELS } from '@/ipc/mock/codex/models';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatState } from './chatModel';
import { useChatStore } from './chatStore';
import { showChat } from './chatTestKit';
import { modelRows } from './modelCatalog';
import { PromptFooter } from './PromptFooter';
import css from './PromptFooter.module.css?raw';

const SLOT = 2;
const PROJECT = '/Users/me/Developer/dotfiles';
const AGENT: Record<
  Provider,
  { is: string; model: string; effort: string; chat: Partial<ChatState> }
> = {
  claude: {
    is: '程式助手：Claude',
    model: 'Opus 5.5',
    effort: 'High',
    chat: { cli: '2.1.325', model: 'claude-opus-5-5', effort: 'high' },
  },
  codex: {
    is: '程式助手：Codex',
    model: MOCK_CODEX_MODELS[0]?.label ?? '',
    effort: 'Medium',
    chat: {
      model: MOCK_CODEX_MODELS[0]?.id,
      effort: 'medium',
      modelChoices: modelRows(MOCK_CODEX_MODELS),
      efforts: ['low', 'medium', 'high'],
    },
  },
};
const ORDER = ['next', 'build', 'worktree', 'mode', 'agent', 'folder', 'effort', 'model'];

/** How many of the row's parts have to step back before it fits. */
let toFold = 0;
let resized = () => {};
let dispose = () => {};

beforeEach(() => {
  toFold = 0;
  resized = () => {};
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const { style, dataset } = this as HTMLElement;
    const folded = dataset.folded?.split(' ').length ?? 0;
    const isShort = style.width === 'max-content' && folded < toFold;
    return new DOMRect(0, 0, isShort ? 500 : 400, 28);
  });
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(private readonly told: () => void) {}
      observe(element: Element) {
        if (element === row()) resized = this.told;
      }
      unobserve() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  dispose();
  dispose = () => {};
  act(() => useTerminalStore.getState().closeAll());
  useChatStore.setState({ chats: {}, viewers: {} });
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function footer(provider: Provider, patch: Partial<ChatState> = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(SLOT, 'signedIn');
  const tab = useTerminalStore
    .getState()
    .openTab(SLOT, 'claude', PROJECT, { chat: true, provider });
  showChat(tab, {
    engine: { choice: null, inUse: 'cli', isSwitching: false },
    mode: 'default',
    ...AGENT[provider].chat,
    ...patch,
  });
  const view = renderWithProviders(
    <PromptFooter tabId={tab} panel={null} onPanelChange={() => {}} readDraft={() => null} />,
    { connection },
  );
  dispose = view.unmount;
  await screen.findByRole('button', { name: AGENT[provider].is });
  await waitFor(() => expect(view.queryClient.isFetching()).toBe(0));
  return view;
}

const row = () => document.querySelector<HTMLElement>('.footer');

/** Has so little room that the first `count` parts step back. */
function narrow(count: number) {
  toFold = count;
  act(() => resized());
}

/** What the tooltip of a control says, which keyboard focus shows at once. */
async function hintOf(user: Awaited<ReturnType<typeof footer>>['user'], control: HTMLElement) {
  await user.tab();
  act(() => control.focus());
  await waitFor(() => expect(control).toHaveAttribute('aria-describedby'));
  const ids = control.getAttribute('aria-describedby')?.split(' ') ?? [];
  return ids.map((id) => document.getElementById(id)?.textContent).join(' ');
}

describe.each(['claude', 'codex'] as const)(
  'the row of a conversation with %s, short of room',
  (provider) => {
    const { is, model, effort } = AGENT[provider];

    it('lets its words go in one order, the model’s name last', async () => {
      await footer(provider);
      expect(row()).not.toHaveAttribute('data-folded');
      for (let count = 1; count <= ORDER.length; count += 1) {
        narrow(count);
        expect(row()).toHaveAttribute('data-folded', ORDER.slice(0, count).join(' '));
      }
      narrow(0);
      expect(row()).not.toHaveAttribute('data-folded');
    });

    it('keeps the name of every control whose word has gone', async () => {
      await footer(provider);
      const names = () =>
        screen
          .getAllByRole('button')
          .map((each) => each.getAttribute('aria-label') ?? each.textContent);
      const before = names();
      narrow(ORDER.length);
      expect(names()).toEqual(before);
      expect(screen.getByRole('checkbox', { name: 'Worktree' })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: is })).toBeInTheDocument();
    });

    it('says the word of what shows only its mark when the pointer rests on it', async () => {
      const { user } = await footer(provider);
      const mode = screen.getByRole('button', { name: /手動核准/ });
      expect(await hintOf(user, mode)).not.toContain('手動核准');
      act(() => mode.blur());
      narrow(ORDER.length);
      expect(await hintOf(user, mode)).toContain('權限模式 · 手動核准');
      const picker = screen.getByRole('button', { name: new RegExp(model.replaceAll('.', '\\.')) });
      expect(await hintOf(user, picker)).toContain(`模型 · ${model} ${effort}`);
    });
  },
);

it('says where builds run on the mark that is left of it', async () => {
  const { user } = await footer('claude');
  const build = screen.queryByRole('button', { name: '硬體加速' });
  if (!build) throw new Error('no control for where builds run');
  narrow(2);
  expect(await hintOf(user, build)).toContain('編譯與測試在哪裡跑 · 硬體加速');
});

describe('the row’s styles', () => {
  const rule = (selector: string) => {
    const start = css.indexOf(`\n\n${selector} {`);
    expect(start, selector).toBeGreaterThanOrEqual(0);
    return css.slice(start, css.indexOf('}', start));
  };

  it('never let one side run over the other: the right one takes the room it needs', () => {
    expect(rule('.right')).toContain('flex: none');
    expect(css).toMatch(/\n\.control\[data-kind="folder"\] \{\n {2}flex: 0 1 auto;/);
  });

  it('are asked for by what is measured alone, not by a width that fits one language', () => {
    expect(css).not.toContain('@container');
    for (const part of ORDER) expect(css, part).toContain(`.footer[data-folded~="${part}"]`);
  });
});
