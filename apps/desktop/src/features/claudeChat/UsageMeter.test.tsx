import { screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { refreshContext, refreshMcp, refreshUsage } from './chatActions';
import { patchChat, showChat } from './chatTestKit';
import type { SaidProvider } from './provider';
import { UsageMeter } from './UsageMeter';

vi.mock('./chatActions', () => ({
  refreshUsage: vi.fn(),
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
  showChatPane: vi.fn(),
}));

const TAB = 'tab';

/** What the daemon's desktop frame says, as the view reads it. */
function say(event: Record<string, unknown>) {
  if (event.kind === 'usage') patchChat(TAB, { usage: event.usage as never });
  else if (event.kind === 'context') {
    const { total, max, percent, categories } = event as never;
    patchChat(TAB, { context: { total, max, percent, categories } });
  }
}

const USAGE = {
  kind: 'usage',
  usage: {
    contextTokens: 33_100,
    contextWindow: 1_000_000,
    contextPercent: 3,
    costUsd: 0,
    rateLimits: [{ kind: 'seven_day', percentUsed: 62, resetsAt: null }],
  },
};

const CONTEXT = {
  kind: 'context',
  model: 'claude-opus-5-5',
  total: 39_300,
  max: 1_000_000,
  percent: 4,
  categories: [
    { name: 'System prompt', tokens: 2_600, kind: 'used' },
    { name: 'System tools', tokens: 34_100, kind: 'used' },
    { name: 'Custom agents', tokens: 0, kind: 'used' },
    { name: 'Something new', tokens: 44, kind: 'used' },
    { name: 'Deferred tools', tokens: 900, kind: 'deferred' },
    { name: 'Free space', tokens: 927_700, kind: 'free' },
    { name: 'Autocompact buffer', tokens: 33_000, kind: 'buffer' },
  ],
};

function meter(isOpen: boolean) {
  return renderWithProviders(<UsageMeter tabId={TAB} isOpen={isOpen} onOpenChange={vi.fn()} />);
}

describe('usage panel', () => {
  beforeEach(() => {
    vi.mocked(refreshUsage).mockClear();
    vi.mocked(refreshContext).mockClear();
    showChat(TAB);
  });

  it('asks for fresh numbers each time it opens', async () => {
    meter(true);
    await screen.findByRole('dialog');
    expect(refreshUsage).toHaveBeenCalledWith(TAB);
    expect(refreshContext).toHaveBeenCalledWith(TAB);
    expect(refreshMcp).toHaveBeenCalledWith(TAB);
  });

  it('asks for nothing while closed', async () => {
    meter(false);
    await screen.findByRole('button');
    expect(refreshUsage).not.toHaveBeenCalled();
  });

  it('shows the limits and what fills the context in one place', async () => {
    say(USAGE);
    say(CONTEXT);
    meter(true);
    const panel = await screen.findByRole('dialog');
    expect(within(panel).getByText('每週')).toBeInTheDocument();
    expect(within(panel).getByText('已使用 62%')).toBeInTheDocument();
    expect(within(panel).getByText('39.3k / 1M tokens')).toBeInTheDocument();
    expect(within(panel).getByText('已使用 4%')).toBeInTheDocument();
    expect(within(panel).getByText('自動壓縮保留 33k')).toBeInTheDocument();
    const legend = within(within(panel).getByRole('list')).getAllByRole('listitem');
    expect(legend.map((row) => row.textContent)).toEqual([
      '系統提示2.6k',
      '內建工具34.1k',
      'Something new44',
    ]);
    // The parts are only drawn: the one control is the MCP list's.
    expect(
      within(panel)
        .getAllByRole('button')
        .map((button) => button.textContent),
    ).toEqual([expect.stringContaining('MCP 伺服器')]);
  });

  it('names every part for a screen reader', async () => {
    say(CONTEXT);
    meter(true);
    await screen.findByRole('dialog');
    expect(
      screen.getByRole('img', { name: /系統提示 2\.6k、內建工具 34\.1k/ }),
    ).toBeInTheDocument();
  });

  it('falls back to the last response’s count until the breakdown comes', async () => {
    say(USAGE);
    meter(true);
    const panel = await screen.findByRole('dialog');
    expect(within(panel).getByText('33.1k / 1M tokens')).toBeInTheDocument();
    expect(within(panel).queryByRole('list')).toBeNull();
  });

  it('says it is waiting when it knows nothing yet', async () => {
    meter(true);
    const panel = await screen.findByRole('dialog');
    expect(within(panel).getByText('正在取得用量…')).toBeInTheDocument();
  });
});

describe('what a limit is called', () => {
  let opened = '';

  afterEach(() => useTerminalStore.getState().closeTab(opened));

  async function namesOf(provider: SaidProvider, ...kinds: string[]) {
    const said = provider === 'codex' ? { provider } : {};
    opened = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true, ...said });
    showChat(opened);
    const rateLimits = kinds.map((kind) => ({ kind, percentUsed: 10, resetsAt: null }));
    patchChat(opened, { usage: { ...USAGE.usage, rateLimits } });
    renderWithProviders(<UsageMeter tabId={opened} isOpen onOpenChange={vi.fn()} />);
    const bars = within(await screen.findByRole('dialog')).getAllByRole('progressbar');
    return bars.slice(0, kinds.length).map((bar) => bar.getAttribute('aria-label'));
  }

  it('is Claude Code’s own word for it', async () => {
    const names = await namesOf('claude', 'five_hour', 'seven_day', 'seven_day_opus');
    expect(names).toEqual(['工作階段上限', '每週', 'seven_day_opus']);
  });

  it('is how long it lasts with Codex, which has them of any length', async () => {
    const kinds = ['five_hour', 'seven_day', '3_days', '24_hours', '90_minutes', 'credits'];
    const names = ['5 小時', '每週', '3 天', '24 小時', '90 分鐘', 'credits'];
    expect(await namesOf('codex', ...kinds)).toEqual(names);
  });
});
