import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CrewTask } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { CrewAgents } from './fields';
import { resetAgentsOpen } from './openAgents';
import { chooseForm, type StripForm } from './stripForm';
import { TaskAgents } from './TaskAgents';

describe('the strip’s form', () => {
  const widths = { full: 300, short: 160, pairs: 80 };

  it('is the widest that fits whole, never one cut short', () => {
    expect(chooseForm(400, widths)).toBe('full');
    expect(chooseForm(301, widths)).toBe('full');
    // A pixel short of the sentence, the short words keep every number.
    expect(chooseForm(300, widths)).toBe('short');
    expect(chooseForm(161, widths)).toBe('short');
    expect(chooseForm(160, widths)).toBe('pairs');
    expect(chooseForm(40, widths)).toBe('pairs');
  });

  it('is the sentence where nothing was laid out to measure', () => {
    expect(chooseForm(0, widths)).toBe('full');
    expect(chooseForm(200, { full: 0, short: 0, pairs: 0 })).toBe('full');
  });
});

const AGENTS: CrewAgents = { running: 3, done: 9, failed: 1, items: [] };
const TASK = { id: 't00003', title: '登入狀態與權杖更新', goal: 'o1role' } as CrewTask;

/** Lays the strip out as a browser would: the room `room`, each form as wide as `widths` says. */
function laidOut(room: number, widths: Readonly<Record<StripForm, number>>) {
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.dataset.place ? room : 0;
  });
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
    this: HTMLElement,
  ) {
    const form = this.dataset.form as StripForm | undefined;
    return { width: form ? widths[form] : 0 } as DOMRect;
  });
}

afterEach(() => {
  vi.restoreAllMocks();
  act(() => resetAgentsOpen());
});

it('keeps all three counts in whichever form the room allows', async () => {
  const widths = { full: 380, short: 190, pairs: 96 };
  for (const [room, form, words] of [
    [500, 'full', '3 個子代理執行中 · 9 個完成 · 1 個失敗'],
    [300, 'short', '執行 3 · 完成 9 · 失敗 1'],
    [150, 'pairs', '391'],
  ] as const) {
    laidOut(room, widths);
    const view = renderWithProviders(<TaskAgents task={TASK} agents={AGENTS} place="rail" />);
    const strip = await screen.findByRole('button', {
      name: '3 個子代理執行中，9 個完成，1 個失敗',
    });
    expect(strip).toHaveAttribute('data-form', form);
    expect(strip).toHaveTextContent(words);
    // Whatever shows, the whole line is what it is called and what its tooltip says.
    expect(strip).toHaveAttribute('title', '3 個子代理執行中，9 個完成，1 個失敗');
    view.unmount();
    vi.restoreAllMocks();
  }
});

it('is one the arrow keys reach in the rail, and a Tab stop in a task’s details', async () => {
  const rail = renderWithProviders(<TaskAgents task={TASK} agents={AGENTS} place="rail" />);
  expect(await screen.findByRole('button', { name: /子代理/ })).toHaveAttribute('tabindex', '-1');
  rail.unmount();
  renderWithProviders(<TaskAgents task={TASK} agents={AGENTS} place="details" />);
  expect(await screen.findByRole('button', { name: /子代理/ })).not.toHaveAttribute('tabindex');
});
