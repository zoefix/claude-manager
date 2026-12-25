import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { ErrorCode } from '@/ipc/types';
import { codexAlone, ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ErrorNotice } from './ErrorNotice';
import { errorInstance } from './useErrorActions';

describe('the account an error is about', () => {
  const work = sampleInstance('work');
  const studio = codexAlone(sampleInstance('personal'));

  it.each([
    [{ account: 'claude1' }, work],
    [{ account: 'codex2' }, studio],
    [{ account: 'Personal' }, studio],
    [{ accounts: 'codex2, claude1' }, studio],
    // The second account has no Claude any more.
    [{ account: 'claude2' }, undefined],
  ])('is the one that goes by what it says (%o)', (params, found) => {
    const error = { code: 'instance_not_running' as const, message: 'not running', params };
    expect(errorInstance([work, studio], error)).toBe(found);
  });
});

describe('the proxy an account’s error offers to edit', () => {
  it.each<[ErrorCode, string | null, string]>([
    ['proxy_front_unreachable', 'Seoul Backup', 'Seoul Backup'],
    ['proxy_exit_unreachable', 'Seoul Backup', 'Taipei'],
    ['proxy_exit_no_internet', null, 'Taipei'],
    // A front node pasted with a proxy has no name, and is part of that proxy's link.
    ['proxy_front_unreachable', null, 'Taipei'],
  ])('is the one that does not work: %s, with %s before it', async (code, front, name) => {
    const params = { account: 'Research', proxy: 'Taipei', ...(front ? { front } : {}) };
    const { user, unmount } = renderWithProviders(
      <ErrorNotice error={{ code, message: 'no answer', params }} instanceId={ids.research} />,
    );
    await user.click(await screen.findByRole('button', { name: '編輯代理伺服器' }));
    expect(await screen.findByRole('dialog', { name: `編輯「${name}」` })).toBeVisible();
    unmount();
  });
});

describe('a proxy that could not be read', () => {
  const failed = (params: Record<string, string>) => ({
    code: 'keychain_failed' as const,
    message: 'private details',
    params,
  });

  async function openFrom(params: Record<string, string>) {
    const view = renderWithProviders(
      <ErrorNotice error={failed(params)} instanceId={ids.research} retry={() => {}} />,
    );
    const edit = await screen.findByRole('button', { name: '編輯代理伺服器' });
    const retry = screen.getByRole('button', { name: '重試' });
    const isEditFirst = edit.dataset.variant === 'primary';
    expect(retry.dataset.variant).toBe(isEditFirst ? 'secondary' : 'primary');
    await view.user.click(edit);
    const sheet = within(await screen.findByRole('dialog', { name: `編輯「${params.proxy}」` }));
    return { ...view, sheet, isEditFirst };
  }

  it.each([
    ['Singapore', '更換連結', '這台電腦上沒有存著它的連結，請重新貼上'],
    // The user name was kept with the password, so both are gone.
    ['Taipei', '使用者名稱', '這台電腦上沒有存著帳號密碼，請重新填寫'],
  ])('is entered again when nothing is stored for it: %s', async (proxy, field, note) => {
    const { sheet, isEditFirst, unmount } = await openFrom({ reason: 'not_stored', proxy });
    expect(isEditFirst).toBe(true);
    await waitFor(() => expect(sheet.getByLabelText(field)).toHaveFocus());
    expect(sheet.getByText(note)).toBeVisible();
    // Nothing in it says that the keychain keeps something.
    for (const input of sheet.getAllByRole('textbox')) {
      expect(input.getAttribute('placeholder') ?? '').not.toContain('鑰匙圈');
    }
    expect(sheet.queryByText(/鑰匙圈/)).toBeNull();
    unmount();
  });

  it.each(['Singapore', 'Taipei'])('is read again first otherwise: %s', async (proxy) => {
    const { sheet, isEditFirst, unmount } = await openFrom({ proxy });
    expect(isEditFirst).toBe(false);
    await waitFor(() => expect(sheet.getByLabelText('名稱')).toHaveFocus());
    expect(sheet.queryByText(/這台電腦上沒有存著/)).toBeNull();
    unmount();
  });
});

describe('a version of Claude Code that cannot be had', () => {
  it('leads to where another one is chosen', async () => {
    const params = { account: 'Research', version: '2.1.999' };
    const { user, unmount } = renderWithProviders(
      <ErrorNotice
        error={{ code: 'claude_version_unavailable', message: 'no such release', params }}
        instanceId={ids.research}
      />,
    );
    await user.click(await screen.findByRole('button', { name: '選擇版本' }));
    const settings = within(await screen.findByRole('dialog', { name: /Research/ }));
    expect(settings.getByRole('tab', { name: '一般', selected: true })).toBeInTheDocument();
    const version = within(await settings.findByRole('group', { name: '版本' }));
    await waitFor(() =>
      expect(version.getByRole('button', { name: /Claude Code$/ })).toHaveFocus(),
    );
    unmount();
  });
});
