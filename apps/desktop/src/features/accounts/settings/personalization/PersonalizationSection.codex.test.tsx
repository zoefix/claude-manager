// What Codex is told in all conversations of an account: a file of its own beside Claude's, chosen
// where the account has both as everywhere in its settings, with edits that wait for a save of
// their own.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { getUiPreferences, rememberSettingsProvider, setUiPreferences } from '@/app/uiPreferences';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import type { InstanceView, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Button } from '@/ui/Button';
import { useInstructionDrafts } from './instructionDrafts';
import { PersonalizationSection } from './PersonalizationSection';

const FALLBACK = '專案裡沒有 AGENTS.md 時，Codex 會讀那裡的 CLAUDE.md，不用另外寫一份。';

/** An account with both, of which the person looked at `last` before. */
async function fixture(id: string = ids.personal, last: Provider = 'claude') {
  rememberSettingsProvider(id, last);
  const connection = createMockConnection({ live: false, latency: 0 });
  const add = { instance: id, provider: 'codex' } as const;
  return { connection, view: await connection.client.call('instance.addProvider', add) };
}

const codexAlone = (view: InstanceView): InstanceView => ({
  ...view,
  instance: { ...view.instance, hasClaude: false },
});

const render = (connection: MockConnection, view: InstanceView) =>
  renderWithProviders(<PersonalizationSection view={view} />, { connection });

const editorOf = (file: string) => screen.findByRole('textbox', { name: `${file} 內容` });
const value = (element: HTMLElement) => (element as HTMLTextAreaElement).value;
const choice = () => screen.queryByRole('tablist', { name: '要編輯誰的指示' });
const agents = async () => within(await screen.findByRole('tablist', { name: '要編輯誰的指示' }));
const tab = async (name: string) => (await agents()).getByRole('tab', { name });
const save = () => screen.getByRole('button', { name: /^儲存/ });

afterEach(() => {
  useInstructionDrafts.setState({ drafts: {} });
  setUiPreferences({ settingsProvider: {} });
});

describe('personal instructions for Codex', () => {
  it('stand beside Claude’s, one file at a time', async () => {
    const { connection, view } = await fixture();
    const { user, unmount } = render(connection, view);

    expect(value(await editorOf('CLAUDE.md'))).toContain('# 個人指示');
    const [first, second, ...more] = (await agents()).getAllByRole('tab');
    expect(more).toEqual([]);
    expect(first).toHaveAccessibleName('Claude');
    expect(first).toHaveAttribute('aria-selected', 'true');
    expect(second).toHaveAccessibleName('Codex');
    expect(second).toHaveAttribute('aria-posinset', '2');
    expect(second).toHaveAttribute('aria-setsize', '2');
    expect(screen.queryByText(FALLBACK)).toBeNull();

    await user.click(second as HTMLElement);
    const text = await editorOf('AGENTS.md');
    expect(text).toHaveValue('');
    expect(screen.queryByRole('textbox', { name: 'CLAUDE.md 內容' })).toBeNull();
    const card = within(screen.getByRole('tabpanel', { name: 'Codex' }));
    expect(card.getByRole('group', { name: '個人指示' })).toContainElement(text);
    expect(screen.getByText('/home/george/.codex/AGENTS.md')).toBeInTheDocument();
    expect(screen.getByText('尚未建立，儲存後會建立')).toBeInTheDocument();
    expect(screen.getByText(FALLBACK)).toBeInTheDocument();

    await user.type(text, '用英文回覆');
    await user.click(save());
    await screen.findByText('已儲存');
    const instance = view.instance.id;
    const codex = await connection.client.call('codex.instructions', { instance });
    expect(codex.content).toBe('用英文回覆');
    const claude = await connection.client.call('instructions.get', { instance });
    expect(claude.content).not.toContain('用英文回覆');
    unmount();
  });

  it('keep unsaved edits apart, and say which of them wait out of sight', async () => {
    const { connection, view } = await fixture();
    const { user, unmount } = render(connection, view);
    await user.type(await editorOf('CLAUDE.md'), '給 Claude 的');
    expect(await tab('Claude')).toHaveAttribute('aria-selected', 'true');

    await user.click(await tab('Codex'));
    expect(await editorOf('AGENTS.md')).toHaveValue('');
    expect(await tab('Claude，尚未儲存')).toHaveAttribute('aria-selected', 'false');
    await user.type(await editorOf('AGENTS.md'), '給 Codex 的');

    await user.click(await tab('Claude，尚未儲存'));
    expect(value(await editorOf('CLAUDE.md'))).toMatch(/給 Claude 的$/);
    expect(await tab('Codex，尚未儲存')).toHaveAttribute('aria-selected', 'false');
    await user.click(save());
    await screen.findByText('已儲存');
    unmount();

    // Whoever comes back is told of the edits that wait to be saved.
    const again = render(connection, view);
    expect(await tab('Claude')).toHaveAttribute('aria-selected', 'true');
    await again.user.click(await tab('Codex，尚未儲存'));
    expect(await editorOf('AGENTS.md')).toHaveValue('給 Codex 的');
    expect(await tab('Codex')).toHaveAttribute('aria-selected', 'true');
    again.unmount();
  });

  it('are explained behind ⓘ', async () => {
    const { connection, view } = await fixture(ids.personal, 'codex');
    const { user, unmount } = render(connection, view);
    await editorOf('AGENTS.md');
    await user.click(screen.getByRole('button', { name: '關於個人指示' }));
    expect(await screen.findByRole('dialog', { name: '關於個人指示' })).toHaveTextContent(
      /^這個帳號的 Codex 在每個專案、每次對話都會遵循這裡的指示/,
    );
    unmount();
  });

  it('are those of the agent looked at elsewhere in the settings, and the other way round', async () => {
    const { connection } = await fixture();
    function Open() {
      const dialogs = useDialogs();
      const settings = { kind: 'accountSettings', instanceId: ids.personal } as const;
      return <Button onPress={() => dialogs.open(settings)}>settings</Button>;
    }
    const { user, unmount } = renderWithProviders(<Open />, { connection });
    await user.click(await screen.findByRole('button', { name: 'settings' }));
    const section = (name: string) => screen.findByRole('tab', { name });
    const inGeneral = async (name: RegExp) =>
      within(await screen.findByRole('tablist', { name: '程式助手' })).getByRole('tab', { name });

    expect(await inGeneral(/^Claude，/)).toHaveAttribute('aria-selected', 'true');
    await user.click(await inGeneral(/^Codex，/));
    await user.click(await section('個性化'));
    expect(await tab('Codex')).toHaveAttribute('aria-selected', 'true');
    expect(await editorOf('AGENTS.md')).toBeInTheDocument();

    await user.click(await tab('Claude'));
    expect(await editorOf('CLAUDE.md')).toBeInTheDocument();
    expect(getUiPreferences().settingsProvider).toEqual({ [ids.personal]: 'claude' });
    await user.click(await section('一般'));
    expect(await inGeneral(/^Claude，/)).toHaveAttribute('aria-selected', 'true');
    unmount();
  });

  it('ask what to keep when Linux changed the file meanwhile', async () => {
    const { connection, view } = await fixture();
    const instance = view.instance.id;
    const { user, unmount } = render(connection, codexAlone(view));
    await user.type(await editorOf('AGENTS.md'), '我的修改');
    await connection.client.call('codex.saveInstructions', {
      instance,
      content: '終端機裡寫的\n',
      revision: null,
    });
    await user.click(save());

    await screen.findByText('你編輯時，沙箱裡的 AGENTS.md 被改過了。');
    await user.click(screen.getByRole('button', { name: '保留我的版本' }));
    await waitFor(() => expect(save()).toBeEnabled());
    await user.click(save());
    await screen.findByText('已儲存');
    const saved = await connection.client.call('codex.instructions', { instance });
    expect(saved.content).toBe('我的修改');
    unmount();
  });

  it('are the only ones of an account without Claude, with nothing to choose', async () => {
    const { connection, view } = await fixture();
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = render(connection, codexAlone(view));

    expect(await editorOf('AGENTS.md')).toBeInTheDocument();
    expect(choice()).toBeNull();
    expect(screen.getByRole('region', { name: 'Codex 個人指示' })).toBeInTheDocument();
    expect(call.mock.calls.some(([method]) => method === 'instructions.get')).toBe(false);
    unmount();
  });

  it('are not there for an account without Codex', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const view = await connection.client.call('instance.get', { instance: ids.personal });
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = render(connection, view);

    expect(await editorOf('CLAUDE.md')).toBeInTheDocument();
    expect(choice()).toBeNull();
    expect(call.mock.calls.some(([method]) => method === 'codex.instructions')).toBe(false);
    unmount();
  });

  it('wait for a stopped account to be started', async () => {
    const { connection, view } = await fixture(ids.research);
    const { user, unmount } = render(connection, view);
    await screen.findByText('CLAUDE.md 存在這個帳號的沙箱裡，啟動後才能讀取和編輯。');

    await user.click(await tab('Codex'));
    expect(
      await screen.findByText('AGENTS.md 存在這個帳號的沙箱裡，啟動後才能讀取和編輯。'),
    ).toBeInTheDocument();
    expect(screen.queryByRole('textbox')).toBeNull();
    unmount();
  });
});
