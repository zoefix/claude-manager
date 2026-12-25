import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockCodexCase, MockCodexSignInEnd } from '@/ipc/mock/codex/cases';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';

function Opener({ onDone }: { onDone?: () => void }) {
  const { open } = useDialogs();
  return (
    <button
      type="button"
      onClick={() => open({ kind: 'codexSignIn', instanceId: ids.personal, onDone })}
    >
      開始
    </button>
  );
}

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
});

async function openFor(which: MockCodexCase, end: MockCodexSignInEnd, onDone?: () => void) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(2, which);
  connection.scenarios.codex.signInEnds(end);
  const call = vi.spyOn(connection.client, 'call');
  const { user, unmount } = renderWithProviders(<Opener onDone={onDone} />, { connection });
  dispose = unmount;
  await user.click(await screen.findByRole('button', { name: '開始' }));
  const sheet = within(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' }));
  return { sheet, user, call, connection };
}

const signIns = (call: Awaited<ReturnType<typeof openFor>>['call']) =>
  call.mock.calls.filter(([method]) => method === 'codex.signIn');

/** The first line of each alert that comes up, as a screen reader is given them. */
function hearAlerts() {
  const heard: (string | null | undefined)[] = [];
  const observer = new MutationObserver((changes) => {
    for (const added of changes.flatMap((change) => [...change.addedNodes])) {
      if (!(added instanceof Element)) continue;
      for (const each of [added, ...added.querySelectorAll('*')]) {
        if (each.matches('[role=alert]')) heard.push(each.querySelector('p')?.textContent);
      }
    }
  });
  observer.observe(document.body, { childList: true, subtree: true });
  onTestFinished(() => observer.disconnect());
  return heard;
}

describe('signing in to Codex in a sheet', () => {
  it('starts at once, says who it is, is heard once, and goes by itself', async () => {
    const onDone = vi.fn();
    const { sheet, call } = await openFor('ended', 'done', onDone);
    expect(await sheet.findByText('登入好了')).toBeVisible();
    expect(sheet.getByText('dev@example.org')).toBeVisible();
    expect(signIns(call)).toHaveLength(1);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 3000 });
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it('goes on with the one under way', async () => {
    const { sheet, call } = await openFor('codeSignIn', 'waits');
    expect(sheet.getByText('WXYZ-1234')).toBeVisible();
    expect(signIns(call)).toHaveLength(0);
  });

  it('is called off with the sheet’s own button, which closes it', async () => {
    const { sheet, user, call } = await openFor('signedOut', 'waits');
    await sheet.findByRole('button', { name: '再開一次' });
    await user.click(sheet.getByRole('button', { name: '取消' }));
    expect(call).toHaveBeenCalledWith('codex.cancelSignIn', { instance: ids.personal });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('says why it failed, and tries again right there', async () => {
    const onDone = vi.fn();
    const { sheet, user, call } = await openFor('signedOut', 'failed', onDone);
    expect(await sheet.findByText('沒能登入 Codex')).toBeVisible();
    await user.click(sheet.getByRole('button', { name: '重試' }));
    await waitFor(() => expect(signIns(call)).toHaveLength(2));
    expect(onDone).not.toHaveBeenCalled();
  });

  const ENDS: [string, (connection: MockConnection) => unknown][] = [
    [
      'another window calls it off',
      ({ client }) => client.call('codex.cancelSignIn', { instance: ids.personal }),
    ],
    [
      'the account stops',
      ({ client }) => client.call('instance.stop', { instance: ids.personal, force: false }),
    ],
    [
      'the background service restarts',
      ({ scenarios }) => {
        scenarios.crash();
        // Nothing of a sign-in outlives the service.
        scenarios.codex.play(2, 'signedOut');
      },
    ],
  ];
  it.each(ENDS)('stays and says that it stopped, to start over, once %s', async (_, end) => {
    const onDone = vi.fn();
    const { sheet, user, call, connection } = await openFor('signedOut', 'waits', onDone);
    await sheet.findByRole('button', { name: '再開一次' });
    sheet.getByRole('button', { name: '取消' }).focus();
    await end(connection);
    const notice = within(await sheet.findByRole('alert', {}, { timeout: 5000 }));
    expect(notice.getByText('登入停了')).toBeVisible();
    const again = notice.getByRole('button', { name: '重新登入' });
    expect(again).toHaveFocus();
    await user.click(again);
    expect(await sheet.findByRole('list', { name: '登入進度' })).toBeVisible();
    expect(sheet.queryByText('登入停了')).toBeNull();
    expect(signIns(call)).toHaveLength(2);
    expect(onDone).not.toHaveBeenCalled();
  });

  it('tells a screen reader of a failure once, and of nothing that did not happen', async () => {
    const heard = hearAlerts();
    const { sheet, user, connection } = await openFor('signedOut', 'failed');
    await sheet.findByText('沒能登入 Codex');
    connection.scenarios.codex.signInEnds('waits');
    await user.click(sheet.getByRole('button', { name: '重試' }));
    await sheet.findByRole('button', { name: '再開一次' });
    await user.click(sheet.getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(heard).toEqual(['沒能登入 Codex']);
  });
});
