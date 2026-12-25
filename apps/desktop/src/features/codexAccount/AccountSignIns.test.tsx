import { screen, waitFor, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AccountLogin } from '@/features/accounts/AccountLogin';
import { AccountRow } from '@/features/accounts/AccountRow';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import { useInstanceById } from '@/ipc/queries';
import { codexAlone, ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountSignIns } from './AccountSignIns';

function Row() {
  const view = useInstanceById(ids.personal);
  return view ? <AccountRow view={view} /> : null;
}

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
  vi.restoreAllMocks();
});

/** Lays everything out in 160 pixels, of which it needs `needs` to stand uncut. */
function layOut(needs: number) {
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const isWhole = (this as HTMLElement).style?.width === 'max-content';
    return new DOMRect(0, 0, isWhole ? needs : 160, 16);
  });
}

async function show(which: MockCodexCase | null, prepare?: (connection: MockConnection) => void) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (which) connection.scenarios.codex.play(2, which);
  prepare?.(connection);
  const rendered = renderWithProviders(<Row />, { connection });
  dispose = rendered.unmount;
  await screen.findByText('Personal');
  return rendered;
}

/** What stands beside each provider's name, as a screen reader says it. */
const lines = () =>
  screen.getAllByRole('term').map((term) => {
    const said = term.nextElementSibling?.querySelector('.visually-hidden, p > span:last-child');
    return `${term.textContent}: ${said?.textContent}`;
  });

describe('who an account is signed in as, on its card', () => {
  it('has a line under each name where it has both', async () => {
    await show('signedIn');
    expect(lines()).toEqual(['Claude: hello@example.net', 'Codex: dev@example.org']);
  });

  it('leaves the names out, both of them, where somebody would be cut beside them', async () => {
    layOut(161);
    const { user, container, router } = await show('signedIn');
    expect(container.querySelector('dl')).toHaveAttribute('data-short');
    // A screen reader still has them, and the mouse finds them on the icons.
    expect(lines()).toEqual(['Claude: hello@example.net', 'Codex: dev@example.org']);
    const [claude, codex] = [...container.querySelectorAll('dt button')];
    for (const mark of [claude, codex]) if (mark) await user.hover(mark);
    expect(await screen.findByRole('tooltip')).toHaveTextContent('Codex');
    // A press there leads where one on the rest of the row does.
    if (codex) await user.click(codex);
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/2'));
  });

  it('keeps the names where everybody fits beside them', async () => {
    layOut(160);
    const { container } = await show('signedIn');
    expect(container.querySelector('dl')).not.toHaveAttribute('data-short');
  });

  it.each(['personal', 'work', 'research'] as const)(
    'is Claude’s own line, as it always was, for one without Codex (%s)',
    async (account) => {
      const view = sampleInstance(account);
      const drawn = async (ui: ReactNode) => {
        const { container, unmount } = renderWithProviders(ui);
        await waitFor(() => expect(container.querySelector('p')).not.toBeNull());
        const html = container.innerHTML;
        unmount();
        return html;
      };
      expect(await drawn(<AccountSignIns view={view} />)).toBe(
        await drawn(<AccountLogin status={view.status} />),
      );
    },
  );

  it('says nothing of Codex on the card of an account without it', async () => {
    await show(null);
    expect(screen.queryByRole('term')).toBeNull();
    expect(screen.queryByText(/Codex/)).toBeNull();
  });

  it('is Codex’s own line for an account with Codex alone', async () => {
    const alone = codexAlone(sampleInstance('personal'));
    dispose = renderWithProviders(<AccountSignIns view={alone} />).unmount;
    expect((await screen.findAllByText('dev@example.org'))[0]).toBeVisible();
    expect(screen.queryByRole('term')).toBeNull();
    expect(screen.queryByText('hello@example.net')).toBeNull();
  });

  it.each([
    ['signedOut', '尚未登入'],
    ['leftBehind', '需要重新登入 Codex'],
    ['installing', '正在安裝'],
    ['serverFailed', '已安裝'],
    ['signedInKey', '用 API 金鑰登入'],
  ] as const)('says how Codex stands where it names nobody (%s)', async (which, said) => {
    await show(which);
    expect(lines()).toEqual(['Claude: hello@example.net', `Codex: ${said}`]);
    expect(screen.queryByRole('status')).toBeNull();
  });
});

describe('the name on the card of an account with both', () => {
  it('has both commands beside it, and none where the line is too short for them', async () => {
    layOut(160);
    const { container, unmount } = await show('signedIn');
    const line = screen.getByText('codex2').closest('p');
    expect(line).toHaveTextContent('Personalclaude2codex2');
    expect(line).not.toHaveAttribute('data-short');
    unmount();
    layOut(161);
    await show('signedIn');
    expect(screen.getByText('codex2').closest('p')).toHaveAttribute('data-short');
    expect(container).toBeEmptyDOMElement();
  });

  it('leaves the line of an account with one command alone', async () => {
    layOut(161);
    await show(null);
    expect(screen.getByText('claude2').closest('p')).not.toHaveAttribute('data-short');
  });
});

describe('the card of an account with Codex alone', () => {
  it('has nothing of Claude: its name, its menu, and no desktop app to open', async () => {
    const { container } = await show('signedIn', ({ scenarios }) =>
      scenarios.codex.takeClaudeOut(2),
    );
    expect(screen.getByText('codex2')).toBeVisible();
    expect(await screen.findByRole('link', { name: /^Personal，/ })).toHaveAccessibleName(
      expect.stringContaining('codex2'),
    );
    expect(screen.queryByRole('button', { name: '開啟 Personal 的桌面版' })).toBeNull();
    expect(screen.getByRole('button', { name: '開啟 Personal 的 Chrome' })).toBeVisible();
    expect(container).not.toHaveTextContent(/claude/i);
  });

  it('says nothing of Claude once its Codex has to sign in again', async () => {
    await show('ended', ({ scenarios }) => scenarios.codex.takeClaudeOut(2));
    expect(screen.getByRole('status')).toHaveTextContent(
      /^Personal 的 Codex 需要重新登入。登入 Codex$/,
    );
  });
});

describe('a card whose Codex has to sign in again', () => {
  it('says so on Codex’s line alone, and signs in from there', async () => {
    const { user } = await show('ended');
    expect(lines()).toEqual(['Claude: hello@example.net', 'Codex: dev@example.org，需要重新登入']);
    const notice = within(screen.getByRole('status'));
    expect(notice.getByText('Personal 的 Codex 需要重新登入。Claude 不受影響。')).toBeVisible();
    await user.click(notice.getByRole('button', { name: '登入 Codex' }));
    expect(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' })).toBeVisible();
    // It goes by itself once that went well.
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 4000 });
    expect(lines()).toEqual(['Claude: hello@example.net', 'Codex: dev@example.org']);
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('says it beside Claude’s own, each with its own button', async () => {
    await show('ended', ({ scenarios }) => scenarios.signInEnded(2, true));
    const notices = screen.getAllByRole('status').map((each) => each.textContent);
    expect(notices).toEqual([
      'Personal 的 Claude CLI 登入已結束。重新登入之前，不會派協作任務給 Claude。登入 CLI',
      'Personal 的 Codex 需要重新登入。Claude 不受影響。登入 Codex',
    ]);
  });
});
