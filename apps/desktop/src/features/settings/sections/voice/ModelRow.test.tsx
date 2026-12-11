import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { VoiceLlm, VoiceModels } from '@/ipc/types';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { filterModels, modelOptions } from './ModelCombo';
import { VoiceSettings } from './VoiceSettings';

beforeEach(() => {
  pretendPlatform('mac');
  const access = { microphone: 'granted', accessibility: 'granted', hotkey: 'active' };
  mockIPC((command) => (command === 'voice_permissions' ? access : null), {
    shouldMockEvents: true,
  });
});

afterEach(() => {
  clearMocks();
  delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

/** Voice input on, with these language model settings and, unless told otherwise, a key. */
async function setUp(llm: Partial<VoiceLlm> = {}, hasKey = true): Promise<MockConnection> {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { voice } = await connection.client.call('prefs.get', null);
  await connection.client.call('prefs.update', {
    voice: { ...voice, enabled: true, llm: { ...voice.llm, ...llm } },
  });
  if (hasKey) await connection.client.call('voice.setKey', { part: 'llm', key: 'sk-1' });
  return connection;
}

async function savedModel(connection: MockConnection) {
  return (await connection.client.call('prefs.get', null)).voice.llm.model;
}

/** The `voice.models` calls, answered only when the test says so. */
function holdModels(connection: MockConnection) {
  const pending: { baseUrl: string; protocol: string; answer: (models: VoiceModels) => void }[] =
    [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = ((method: string, params: never) => {
    if (method !== 'voice.models') return call(method as never, params);
    const { protocol, baseUrl } = params as { protocol: string; baseUrl: string };
    return new Promise((resolve) => pending.push({ protocol, baseUrl, answer: resolve }));
  }) as typeof connection.client.call;
  return pending;
}

const modelRow = () => {
  const row = screen.getByText('模型', { selector: '[id]' }).closest('[data-layout]');
  if (!row) throw new Error('no model row');
  return row as HTMLElement;
};

describe('the model list', () => {
  it('lists the models the service gives and narrows them as you type', async () => {
    const connection = await setUp();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const model = await screen.findByRole('combobox', { name: '模型' });
    await waitFor(() => expect(model).toBeEnabled());

    await user.click(model);
    const all = await screen.findAllByRole('option');
    expect(all.map((option) => option.textContent)).toEqual([
      'gpt-5',
      'gpt-4.1',
      'deepseek-chat',
      'deepseek-reasoner',
      'doubao-seed-1-6-250615',
      'doubao-seed-1-6-flash-250615',
    ]);

    await user.type(model, 'deep');
    await waitFor(() =>
      expect(screen.getAllByRole('option').map((option) => option.textContent)).toEqual([
        'deepseek-chat',
        'deepseek-reasoner',
      ]),
    );
    await user.click(screen.getByRole('option', { name: 'deepseek-chat' }));
    await waitFor(async () => expect(await savedModel(connection)).toBe('deepseek-chat'));
    expect(model).toHaveValue('deepseek-chat');
    unmount();
  });

  it('shows a name with its id when the service gives one', async () => {
    const connection = await setUp({ protocol: 'anthropic' });
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const model = await screen.findByRole('combobox', { name: '模型' });
    await waitFor(() => expect(model).toBeEnabled());
    await user.click(model);
    const option = await screen.findByRole('option', { name: /Claude Opus 5\.5/ });
    expect(option).toHaveTextContent('claude-opus-5-5');
    // Names narrow the list too.
    await user.type(model, 'haiku');
    await waitFor(() => expect(screen.getAllByRole('option')).toHaveLength(1));
    unmount();
  });

  it('keeps a saved model the list lacks, and never changes it by itself', async () => {
    const connection = await setUp({ model: 'gpt-9-preview' });
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const model = await screen.findByRole('combobox', { name: '模型' });
    await waitFor(() => expect(model).toBeEnabled());
    expect(model).toHaveValue('gpt-9-preview');

    await user.click(model);
    const current = await screen.findByRole('option', {
      name: '目前：gpt-9-preview（清單中沒有）',
    });
    expect(current).toHaveAttribute('aria-selected', 'true');
    expect(screen.getAllByRole('option')[0]).toBe(current);
    await user.keyboard('{Escape}');
    expect(await savedModel(connection)).toBe('gpt-9-preview');
    unmount();
  });

  it('waits for a key, then reads the list once one is saved', async () => {
    const connection = await setUp({}, false);
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const model = await screen.findByRole('combobox', { name: '模型' });
    expect(model).toBeDisabled();
    expect(await within(modelRow()).findByText('先設定金鑰')).toBeVisible();
    expect(within(modelRow()).getByRole('button', { name: '重新讀取模型清單' })).toBeDisabled();

    await user.type(screen.getByLabelText('API 金鑰'), 'sk-1{Enter}');
    await waitFor(() => expect(model).toBeEnabled());
    await user.click(model);
    expect(await screen.findAllByRole('option')).toHaveLength(6);
    unmount();
  });

  it('falls back to typing the name for a service that lists none', async () => {
    const connection = await setUp({ baseUrl: 'https://ark.cn-beijing.volces.com/api/v3' });
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    expect(
      await screen.findByText(
        '這個服務不提供模型清單，請手動輸入模型名稱（火山方舟可填推理接入點 ID）',
      ),
    ).toBeVisible();
    expect(screen.queryByRole('combobox', { name: '模型' })).toBeNull();
    const field = screen.getByRole('textbox', { name: '模型' });
    await user.type(field, 'ep-20250101-abcde{Enter}');
    await waitFor(async () => expect(await savedModel(connection)).toBe('ep-20250101-abcde'));
    unmount();
  });

  it('says why the list could not be read, and tries again', async () => {
    const connection = await setUp();
    const call = connection.client.call.bind(connection.client);
    let failures = 1;
    connection.client.call = ((method: string, params: never) => {
      if (method === 'voice.models' && failures > 0) {
        failures -= 1;
        return Promise.reject(
          new DaemonError({ code: 'voice_unreachable', message: 'timed out', params: {} }),
        );
      }
      return call(method as never, params);
    }) as typeof connection.client.call;
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    expect(await screen.findByText('無法讀取模型清單：連不上語音輸入服務')).toBeVisible();
    await user.click(within(modelRow()).getByRole('button', { name: '重試' }));
    const model = screen.getByRole('combobox', { name: '模型' });
    await waitFor(() => expect(model).toBeEnabled());
    expect(screen.queryByText(/^無法讀取模型清單/)).toBeNull();
    unmount();
  });

  it('never shows a list answered for a protocol or address set before', async () => {
    const connection = await setUp();
    const pending = holdModels(connection);
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    await waitFor(() => expect(pending).toHaveLength(1));

    await user.click(screen.getByRole('radio', { name: 'Anthropic' }));
    await waitFor(() => expect(pending).toHaveLength(2), { timeout: 2000 });
    expect(pending[1]?.protocol).toBe('anthropic');
    pending[1]?.answer({ models: [{ id: 'claude-haiku-5-5', name: 'Claude Haiku 5.5' }] });
    // The answer for OpenAI arrives last, and is not shown.
    pending[0]?.answer({ models: [{ id: 'gpt-5' }] });

    const model = screen.getByRole('combobox', { name: '模型' });
    await waitFor(() => expect(model).toBeEnabled());
    await user.click(model);
    expect((await screen.findAllByRole('option')).map((option) => option.textContent)).toEqual([
      'Claude Haiku 5.5claude-haiku-5-5',
    ]);
    unmount();
  });
});

describe('model options', () => {
  it('puts a saved model the list lacks first, and filters by every word', () => {
    const options = modelOptions(
      [{ id: 'a-large' }, { id: 'b-small', name: 'Bee Small' }, { id: 'c', name: 'c' }],
      'z-old',
    );
    expect(options.map((option) => [option.id, option.name, option.isMissing])).toEqual([
      ['z-old', null, true],
      ['a-large', null, false],
      ['b-small', 'Bee Small', false],
      ['c', null, false],
    ]);
    expect(filterModels(options, 'bee').map((option) => option.id)).toEqual(['b-small']);
    expect(filterModels(options, 'B SMALL').map((option) => option.id)).toEqual(['b-small']);
    expect(filterModels(options, '  ')).toHaveLength(4);
    expect(modelOptions([{ id: 'a' }], 'a')).toHaveLength(1);
  });
});
