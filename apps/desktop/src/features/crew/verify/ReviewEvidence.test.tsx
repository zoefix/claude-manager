import { screen, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { resetChanges } from '../changes/changesStore';
import { crewMock, findTask } from '../crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetChanges();
  dispose?.();
  dispose = null;
});

const EVIDENCE = '$ cargo test -p auth lockout\ntest lockout_survives_a_clock_change ... FAILED';

/** The showcase's review, its first comment with the command it ran, its second with none. */
function open() {
  const { connection, crew } = crewMock();
  crew.showOps();
  dispose = connection.dispose;
  const card = crew.cards.get('th0012');
  const [first, second] = card?.comments ?? [];
  if (first) Object.assign(first, { evidence: EVIDENCE });
  if (second) Object.assign(second, { isUnproven: true });
  const call = vi.spyOn(connection.client, 'call');
  const path = '/team?project=g1cmdv&task=th0012';
  return { ...renderWithProviders(<CrewPage />, { path, route: '/team', connection }), call };
}

it('shows a verifier’s evidence on request, and sends back only what it has evidence for', async () => {
  const { user, call } = open();
  const view = await findTask('審查：登入失敗次數限制');
  const evidence = await within(view).findByRole('button', { name: '證據' });
  expect(evidence).toHaveAttribute('aria-expanded', 'false');
  await user.click(evidence);
  expect(evidence).toHaveAttribute('aria-expanded', 'true');
  expect(within(view).getByText(/lockout_survives_a_clock_change \.\.\. FAILED/)).toBeVisible();
  const unproven = within(view).getByText('未證實');
  expect(unproven).toHaveAttribute('title', '驗證員沒有附證據，這則不能退回給作者');
  expect(within(view).getByRole('checkbox', { name: '選第 1 則意見' })).toBeChecked();
  // The daemon sends back no comment without evidence: it cannot be picked.
  const second = within(view).getByRole('checkbox', { name: '選第 2 則意見' });
  expect(second).not.toBeChecked();
  expect(second).toBeDisabled();
  await user.click(within(view).getByRole('button', { name: '退回給作者（1）' }));
  expect(call).toHaveBeenCalledWith('crew.sendBack', { task: 'th0012', comments: [0] });
  expect(await screen.findByText('已退回給後端')).toBeInTheDocument();
});
