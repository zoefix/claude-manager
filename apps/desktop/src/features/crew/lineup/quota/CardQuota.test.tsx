import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { barsOf, cardWindows } from '@/features/quota/quotaBars';
import type { TeamQuotaReading } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CardQuota } from './CardQuota';

const NOW = Date.parse('2026-11-30T10:00:00Z');
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const at = (ms: number) => new Date(NOW + ms).toISOString();

/** An account's 5 hours and week, read `readAgo` before now; a 5 hours read long ago has reset. */
function readings(readAgo: number): TeamQuotaReading[] {
  return [
    {
      window: 'five_hour',
      minutes: 300,
      source: 'claude_code',
      usedPercent: 93,
      resetsAt: at(Math.min(2 * HOUR + 14 * MINUTE, 5 * HOUR - readAgo)),
      observedAt: at(-readAgo),
    },
    {
      window: 'weekly',
      minutes: 10_080,
      source: 'claude_code',
      usedPercent: 71,
      resetsAt: at(3 * DAY),
      observedAt: at(-readAgo),
    },
  ];
}

async function show(windows: TeamQuotaReading[]) {
  const view = renderWithProviders(
    <CardQuota windows={cardWindows(barsOf({ windows }, NOW))} now={NOW} />,
  );
  await screen.findByText('每週');
  return view;
}

/** The column or line a word of a card's usage is in. */
const windowOf = (text: string) => screen.getByText(text).closest('[data-tone]');

describe('a card’s usage', () => {
  it('keeps a fresh reading as it was: its tone, and when each window resets', async () => {
    const view = await show(readings(4 * MINUTE));
    expect(windowOf('93%')).toHaveAttribute('data-tone', 'warn');
    expect(windowOf('93%')).not.toHaveAttribute('data-stale');
    expect(screen.getByText('2:14 後恢復')).toBeInTheDocument();
    expect(view.container.querySelector('[data-stale]')).toBeNull();
    expect(screen.queryByText(/讀取$/)).toBeNull();
    expect(screen.queryByText(/用完$/)).toBeNull();
    view.unmount();
  });

  it('greys a stale reading whole and says when it was read in place of its reset', async () => {
    const view = await show(readings(20 * HOUR));
    const week = windowOf('71%');
    expect(week).toHaveAttribute('data-stale');
    expect(week?.querySelector('[aria-hidden="true"][data-stale]')).not.toBeNull();
    expect(week).toHaveTextContent('20 小時前讀取');
    expect(week).not.toHaveTextContent('恢復');
    // The 5 hours reset since: its share is not known, and how old the reading is still shows.
    const five = windowOf('5 小時');
    expect(five).toHaveAttribute('data-stale');
    expect(five).toHaveTextContent('—');
    expect(five).toHaveTextContent('20 小時前讀取');
    view.unmount();
  });

  it('says under a window about when it runs out at this rate, in amber within the hour', async () => {
    const runsOut = [25 * MINUTE, 2 * DAY];
    const view = await show(
      readings(4 * MINUTE).map((each, index) => ({ ...each, runsOutAt: at(runsOut[index] ?? 0) })),
    );
    const soon = screen.getByText('約 25 分鐘後用完');
    expect(soon.closest('[data-tone]')).toBe(windowOf('93%'));
    expect(soon).toHaveAttribute('data-soon');
    const later = screen.getByText('約 2 天後用完');
    expect(later.closest('[data-tone]')).toBe(windowOf('71%'));
    expect(later).not.toHaveAttribute('data-soon');
    view.unmount();
  });

  it('says nothing of running out from a stale reading', async () => {
    const view = await show(
      readings(3 * HOUR).map((each) => ({ ...each, runsOutAt: at(25 * MINUTE) })),
    );
    expect(screen.queryByText(/用完$/)).toBeNull();
    view.unmount();
  });

  it('greys a stale window that is nearly full below the two as well', async () => {
    const view = await show([
      ...readings(3 * HOUR),
      {
        window: 'weekly',
        minutes: 10_080,
        name: 'Fable',
        source: 'claude_code',
        usedPercent: 97,
        resetsAt: at(3 * DAY),
        observedAt: at(-3 * HOUR),
      },
    ]);
    expect(windowOf('Fable 每週')).toHaveAttribute('data-stale');
    expect(windowOf('Fable 每週')).toHaveAttribute('data-tone', 'warn');
    view.unmount();
  });
});
