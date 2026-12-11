import { act, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { patchChat, setRunning, showChat } from './chatTestKit';
import { isPlanShown, PlanCard } from './PlanCard';
import type { PlanItem } from './protocol';

const TAB = 'tab';

const steps = (...statuses: PlanItem['status'][]): PlanItem[] =>
  statuses.map((status, index) => ({ content: `Step ${index + 1}`, status }));
const plan = (...statuses: PlanItem['status'][]) =>
  act(() => patchChat(TAB, { plan: steps(...statuses) }));
const running = (isRunning: boolean) => act(() => setRunning(TAB, isRunning));
const card = () => screen.queryByRole('region', { name: '計畫' });
const marksUnderWay = () => screen.queryAllByRole('img', { name: '進行中' });

beforeEach(() => {
  showChat(TAB);
});

describe('PlanCard', () => {
  it('keeps a plan finished in this turn until the turn ends', async () => {
    running(true);
    plan('completed', 'in_progress');
    renderWithProviders(<PlanCard tabId={TAB} />);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
    plan('completed', 'completed');
    expect(card()).toBeInTheDocument();
    running(false);
    expect(card()).not.toBeInTheDocument();
  });

  it('goes with its turn when steps are left, the one under way with it', async () => {
    running(true);
    plan('in_progress', 'pending', 'pending');
    renderWithProviders(<PlanCard tabId={TAB} />);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
    expect(marksUnderWay()).toHaveLength(1);
    running(false);
    expect(card()).not.toBeInTheDocument();
    expect(marksUnderWay()).toEqual([]);
  });

  it('shows nothing for a plan an earlier turn left unfinished', async () => {
    plan('completed', 'in_progress', 'pending');
    renderWithProviders(
      <>
        <p>Drawn</p>
        <PlanCard tabId={TAB} />
      </>,
    );
    expect(await screen.findByText('Drawn')).toBeInTheDocument();
    expect(card()).not.toBeInTheDocument();
    expect(marksUnderWay()).toEqual([]);
  });
});

describe('isPlanShown', () => {
  it('is only while a turn runs, and only with steps', () => {
    expect(isPlanShown(steps('in_progress', 'pending'), true)).toBe(true);
    expect(isPlanShown(steps('completed'), true)).toBe(true);
    expect(isPlanShown([], true)).toBe(false);
    expect(isPlanShown(steps('in_progress', 'pending'), false)).toBe(false);
    expect(isPlanShown(steps('completed'), false)).toBe(false);
  });
});
