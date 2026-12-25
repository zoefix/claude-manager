import { act, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { type ProxyReport, rememberReport } from '@/ipc/proxyChecks';
import type { Provider, ProxyCheck, RecheckProxy } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useExitTest } from './useExitTest';

const FOUND: ProxyCheck = { exitIp: '203.0.113.9', country: 'US', location: null, latencyMs: 1 };
const reportFrom = (country: string): ProxyReport => ({
  state: 'healthy',
  exitIp: '203.0.113.9',
  country,
  latencyMs: 1,
  checkedAt: null,
  error: null,
});

const CHOICES: Record<string, readonly Provider[]> = {
  Claude: ['claude'],
  Codex: ['codex'],
  both: ['claude', 'codex'],
};

/** The company's proxy, which only an account with Claude alone goes through. */
function Form() {
  const [choice, setChoice] = useState<string | null>(null);
  const picked = CHOICES[choice ?? 'Claude'] ?? [];
  const { isTesting, report } = useExitTest(choice && ids.companyTokyo, picked, true);
  return (
    <>
      {choice && (
        <p>
          {isTesting ? 'testing' : 'over'} {report?.country ?? 'unknown'}
        </p>
      )}
      {Object.keys(CHOICES).map((each) => (
        <button key={each} type="button" onClick={() => setChoice(each)}>
          {each}
        </button>
      ))}
    </>
  );
}

/** The form, and a proxy tested by hand: what was asked of it, and how to answer each. */
async function openForm() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client);
  const asked: RecheckProxy[] = [];
  const answers: ((found: ProxyCheck) => void)[] = [];
  connection.client.call = ((method, params) => {
    if (method !== 'proxy.recheck') return original(method, params);
    asked.push(params as RecheckProxy);
    return new Promise((resolve) => {
      answers.push(resolve);
    });
  }) as typeof connection.client.call;
  const { user, queryClient, unmount } = renderWithProviders(<Form />, { connection });
  const choose = async (name: string) => user.click(await screen.findByRole('button', { name }));
  const find = (found: ProxyCheck, at = answers.length - 1) => act(() => answers[at]?.(found));
  const known = (report: ProxyReport) =>
    act(() => rememberReport(queryClient, ids.companyTokyo, report));
  return { asked, choose, find, known, unmount };
}

it.each([
  ['nothing is known of the exit', null, 1],
  ['its country alone does not tell the time zone', 'US', 1],
  ['its country has one time zone', 'JP', 0],
])('tests a proxy only while its time zone is not known: %s', async (_, country, expected) => {
  const { asked, choose, find, known, unmount } = await openForm();
  if (country) known(reportFrom(country));
  await choose('Claude');
  if (expected > 0) {
    expect(await screen.findByText(`testing ${country ?? 'unknown'}`)).toBeVisible();
    // The accounts there have the same agent: nobody is told whom it is for.
    await waitFor(() => expect(asked).toEqual([{ id: ids.companyTokyo }]));
    find(FOUND);
  }
  // Once is enough, though this proxy never tells more than its country.
  expect(await screen.findByText(/^over/)).toBeVisible();
  expect(asked).toHaveLength(expected);
  unmount();
});

describe('for other agents than those of the accounts there', () => {
  it('tests it anew, and what was found for the others is not said of them', async () => {
    const { asked, choose, find, known, unmount } = await openForm();
    known(reportFrom('SG'));
    await choose('Claude');
    expect(await screen.findByText('over SG')).toBeVisible();

    await choose('Codex');
    expect(await screen.findByText('testing unknown')).toBeVisible();
    await waitFor(() => expect(asked).toEqual([{ id: ids.companyTokyo, providers: ['codex'] }]));
    find({ ...FOUND, country: 'JP' });
    expect(await screen.findByText('over JP')).toBeVisible();

    // Back at a choice, what was found for that very one still stands.
    await choose('Claude');
    expect(await screen.findByText('over SG')).toBeVisible();
    await choose('Codex');
    expect(await screen.findByText('over JP')).toBeVisible();
    expect(asked).toHaveLength(1);

    await choose('both');
    expect(await screen.findByText('testing unknown')).toBeVisible();
    await waitFor(() => expect(asked.at(-1)?.providers).toEqual(['claude', 'codex']));
    unmount();
  });

  it('gives an answer that comes late to those it was asked for', async () => {
    const { asked, choose, find, unmount } = await openForm();
    await choose('Codex');
    await waitFor(() => expect(asked).toHaveLength(1));
    await choose('Claude');
    await waitFor(() => expect(asked).toHaveLength(2));
    find({ ...FOUND, country: 'SG' }, 0);
    expect(screen.getByText('testing unknown')).toBeVisible();
    await choose('Codex');
    expect(await screen.findByText('over SG')).toBeVisible();
    expect(asked).toHaveLength(2);
    unmount();
  });
});
