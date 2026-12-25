import { fireEvent, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { MOCK_CODEX_CASES } from '@/ipc/mock/codex/cases';
import { MOCK_ENGINE_CASES } from '@/ipc/mock/engines';
import { useInstanceById } from '@/ipc/queries';
import type { Instance, InstanceView, Language } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { GeneralSection } from './GeneralSection';

/** The account as the page last drew it. */
let drawn: InstanceView | undefined;

function General({ id }: { id: string }) {
  const view = useInstanceById(id);
  drawn = view;
  return view ? <GeneralSection view={view} /> : null;
}

/** An account that runs and has Codex alone. */
async function createCodexAlone({ client }: MockConnection): Promise<Instance> {
  const { instance } = await client.call('instance.create', {
    name: 'Alone',
    timezone: 'UTC',
    hasClaude: false,
    hasCodex: true,
  });
  await client.call('instance.start', { instance: instance.id, wait: true });
  return instance;
}

describe('an account’s name', () => {
  it('leaves Enter and Esc that only pick a Chinese candidate to the input method', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = renderWithProviders(<General id={ids.work} />, { connection });
    const field = await screen.findByRole('textbox', { name: '名稱' });
    const updates = () => call.mock.calls.filter(([method]) => method === 'instance.update');

    fireEvent.change(field, { target: { value: '工作' } });
    // WebKit tells these by keyCode 229 alone, with isComposing false.
    fireEvent.keyDown(field, { key: 'Enter', keyCode: 229 });
    fireEvent.keyDown(field, { key: 'Escape', keyCode: 229 });
    fireEvent.keyDown(field, { key: 'Enter', isComposing: true });
    expect(updates()).toEqual([]);
    expect(field).toHaveValue('工作');

    fireEvent.change(field, { target: { value: '工作帳號' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await waitFor(() =>
      expect(updates()).toEqual([
        ['instance.update', expect.objectContaining({ patch: { name: '工作帳號' } })],
      ]),
    );
    unmount();
    connection.dispose();
  });
});

describe('hiding the avatar badge', () => {
  const name = '隱藏頭像標識';

  it('adds and removes only this account', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('prefs.update', { desktopIconAvatarHidden: [ids.personal] });
    const { unmount } = renderWithProviders(<General id={ids.work} />, { connection });
    const toggle = await screen.findByRole('switch', { name });
    expect(toggle).not.toBeChecked();
    const hidden = async () =>
      (await connection.client.call('prefs.get', null)).desktopIconAvatarHidden;

    fireEvent.click(toggle);
    await waitFor(async () => expect(await hidden()).toEqual([ids.personal, ids.work]));
    await waitFor(() => expect(toggle).toBeChecked());
    fireEvent.click(toggle);
    await waitFor(async () => expect(await hidden()).toEqual([ids.personal]));
    unmount();
    connection.dispose();
  });

  it('cannot be changed while avatars are off for all accounts', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('prefs.update', { desktopIconAvatar: false });
    const { unmount } = renderWithProviders(<General id={ids.work} />, { connection });
    const toggle = await screen.findByRole('switch', { name });
    expect(toggle).toBeDisabled();
    expect(toggle).toHaveAccessibleDescription('已在「設定 › 外觀」為所有帳號關閉頭像');
    unmount();
    connection.dispose();
  });

  it('is about the apps the account really has', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.play(2, 'signedIn');
    const alone = await createCodexAlone(connection);
    const about = async (id: string) => {
      const { unmount } = renderWithProviders(<General id={id} />, { connection });
      const toggle = await screen.findByRole('switch', { name });
      const words = document.getElementById(toggle.getAttribute('aria-describedby') ?? '');
      unmount();
      return words?.textContent;
    };
    expect(await about(ids.work)).toBe('此帳號的 Claude 和 Chrome 在 Dock 只顯示 App 圖示');
    expect(await about(ids.personal)).toBe('此帳號的 Claude 和 Chrome 在 Dock 只顯示 App 圖示');
    expect(await about(alone.id)).toBe('此帳號的 Chrome 在 Dock 只顯示 App 圖示');
    connection.dispose();
  });
});

describe('an account with one agent', () => {
  /** All the page says, to the eye and to a screen reader, but where another can be added. */
  const saidBeside = (add: HTMLElement) =>
    [
      document.body.textContent?.replace(add.textContent ?? '', ''),
      ...[...document.querySelectorAll('[aria-label], [title]')]
        .filter((element) => !add.contains(element))
        .flatMap((element) => [element.getAttribute('aria-label'), element.getAttribute('title')]),
    ].join('\n');

  /** What the page says in each of the states `play` puts the account's agent in. */
  async function readAll(
    connection: MockConnection,
    id: string,
    language: Language,
    states: readonly (() => void)[],
  ): Promise<string[]> {
    const { user, unmount } = renderWithProviders(<General id={id} />, { connection, language });
    const add = await screen.findByRole('region', {
      name: i18n.getFixedT(language)('accountSettings.provider.add.title'),
    });
    const pages: string[] = [];
    for (const play of states) {
      play();
      const { status } = await connection.client.call('instance.get', { instance: id });
      await waitFor(() => expect(drawn?.status).toEqual(status));
      pages.push(saidBeside(add));
    }
    // What a card has to explain is the same in every state.
    const about = screen
      .getAllByRole('button')
      .filter((button) => button.querySelector('.lucide-info') && !add.contains(button));
    expect(about).not.toEqual([]);
    for (const button of about) {
      await user.click(button);
      pages.push((await screen.findByRole('dialog')).textContent ?? '');
      await user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    }
    unmount();
    connection.dispose();
    return pages;
  }

  it.each(LANGUAGES)('is never told of Claude where it has Codex alone: %s', async (language) => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { id, slot } = await createCodexAlone(connection);
    const cases = MOCK_CODEX_CASES.filter((which) => which !== 'none');
    const pages = await readAll(
      connection,
      id,
      language,
      cases.map((which) => () => connection.scenarios.codex.play(slot, which)),
    );
    expect(new Set(pages).size).toBeGreaterThan(cases.length / 2);
    // The home folder of every account is called that, whoever works in it.
    for (const page of pages) expect(page).not.toMatch(/(?<!\/home\/)claude(?! manager)/i);
  });

  it.each(LANGUAGES)('is never told of Codex where it has Claude alone: %s', async (language) => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const pages = await readAll(
      connection,
      ids.personal,
      language,
      MOCK_ENGINE_CASES.map((which) => () => connection.scenarios.engines(2, which)),
    );
    expect(new Set(pages).size).toBeGreaterThan(5);
    for (const page of pages) expect(page).not.toMatch(/codex/i);
  });
});
