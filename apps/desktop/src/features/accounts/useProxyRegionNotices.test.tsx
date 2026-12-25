import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { desktopAppFor } from '@/ipc/desktopApp';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { useInstances } from '@/ipc/queries';
import type { InstancePatch } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { NOTICE_EVERY_MS, useProxyRegionNotices } from './useProxyRegionNotices';

afterEach(() => {
  toastQueue.clear();
  vi.restoreAllMocks();
});

function Notices() {
  useProxyRegionNotices();
  const { data: instances } = useInstances();
  return (
    <ul>
      {instances?.map(({ instance: { id, environment } }) => (
        <li key={id} aria-label={id}>
          {environment.timezone} {environment.locale}
        </li>
      ))}
    </ul>
  );
}

async function watching(connection = createMockConnection({ live: false, latency: 0 })) {
  const { unmount } = renderWithProviders(<Notices />, { connection });
  await screen.findByRole('listitem', { name: ids.personal });
  return { connection, unmount };
}

/** Changes an account and waits until the window shows where it ended up. */
async function change(
  { client }: MockConnection,
  id: string,
  patch: InstancePatch,
  environment: string,
) {
  await act(async () => {
    await client.call('instance.update', { id, patch });
  });
  await waitFor(
    () => expect(screen.getByRole('listitem', { name: id })).toHaveTextContent(environment),
    {
      timeout: 3000,
    },
  );
}

const timezoneNotice = () => screen.queryByRole('alertdialog', { name: /時區改成/ });
const languageNotice = () => screen.queryByRole('alertdialog', { name: /語言改成/ });
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 50)));

/** Personal has a conversation open and keeps its language: only its time zone moves. */
const toTaipei = (connection: MockConnection) =>
  change(
    connection,
    ids.personal,
    { followProxyRegion: true, proxyId: ids.taipei },
    'Asia/Taipei zh_TW.UTF-8',
  );
const toSingapore = (connection: MockConnection) =>
  change(
    connection,
    ids.personal,
    { followProxyRegion: true, proxyId: ids.singapore },
    'Asia/Singapore en_SG.UTF-8',
  );

describe('an account the background service moves to where its proxy comes out', () => {
  it('says a Claude that is open keeps the old time zone', async () => {
    const { connection, unmount } = await watching();
    await toTaipei(connection);
    const notice = await screen.findByRole('alertdialog', { name: 'Personal 的時區改成台北了' });
    expect(notice).toHaveTextContent('已經開著的 Claude 要重開才會用新的');
    unmount();
  });

  it('says so once in ten minutes', async () => {
    const { connection, unmount } = await watching();
    await toTaipei(connection);
    await waitFor(() => expect(timezoneNotice()).toBeInTheDocument());
    act(() => toastQueue.clear());
    await toSingapore(connection);
    await settle();
    expect(timezoneNotice()).not.toBeInTheDocument();

    const later = Date.now() + NOTICE_EVERY_MS;
    vi.spyOn(Date, 'now').mockReturnValue(later);
    await toTaipei(connection);
    await waitFor(() => expect(timezoneNotice()).toBeInTheDocument());
    unmount();
  });

  it('says nothing with nothing open in it, or when the person chose', async () => {
    const { connection, unmount } = await watching();
    await change(connection, ids.research, { proxyId: ids.singapore }, 'Asia/Singapore');
    await change(connection, ids.personal, { timezone: 'Asia/Seoul' }, 'Asia/Seoul');
    await settle();
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    unmount();
  });

  it('says nothing of a time zone where there is no Claude to reopen', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.takeClaudeOut(2);
    const { unmount } = await watching(connection);
    const { status } = await connection.client.call('instance.get', { instance: ids.personal });
    expect(status.sessions).toBeGreaterThan(0);
    await toTaipei(connection);
    await settle();
    expect(timezoneNotice()).not.toBeInTheDocument();
    unmount();
  });

  it('says an open Chrome has to be reopened for a new language', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await desktopAppFor(connection.host).open(ids.work, 'chrome');
    const { unmount } = await watching(connection);
    // Its proxy comes out in Tokyo, where its time zone already was.
    await change(connection, ids.work, { followProxyRegion: true }, 'Asia/Tokyo ja_JP.UTF-8');
    const notice = await screen.findByRole('alertdialog', { name: /^Work 的語言改成了/ });
    expect(notice).toHaveTextContent('語言要重新打開 Work 的 Chrome 才會變');
    expect(timezoneNotice()).not.toBeInTheDocument();
    unmount();
  });

  it('says only the last of two languages that came while it looked for Chrome', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const bridge = desktopAppFor(connection.host);
    await bridge.open(ids.personal, 'chrome');
    const statuses = await bridge.statuses();
    let answer = () => {};
    const answered = new Promise<typeof statuses>((resolve) => {
      answer = () => resolve(statuses);
    });
    vi.spyOn(bridge, 'statuses').mockReturnValue(answered);
    const { unmount } = await watching(connection);
    await toSingapore(connection);
    await toTaipei(connection);
    await act(async () => answer());
    await waitFor(() => expect(languageNotice()).toBeInTheDocument());
    expect(languageNotice()).toHaveAccessibleName('Personal 的語言改成了中文（台灣）');
    unmount();
  });

  it('says each language once in ten minutes while its proxy goes back and forth', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await desktopAppFor(connection.host).open(ids.personal, 'chrome');
    const { unmount } = await watching(connection);
    for (const move of [toSingapore, toTaipei]) {
      await move(connection);
      await waitFor(() => expect(languageNotice()).toBeInTheDocument());
      act(() => toastQueue.clear());
    }
    await toSingapore(connection);
    await settle();
    expect(languageNotice()).not.toBeInTheDocument();
    unmount();
  }, 20_000);

  it('says nothing about the language while Chrome is closed: it reads it as it opens', async () => {
    const { connection, unmount } = await watching();
    await change(connection, ids.work, { followProxyRegion: true }, 'Asia/Tokyo ja_JP.UTF-8');
    await settle();
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    unmount();
  });
});
