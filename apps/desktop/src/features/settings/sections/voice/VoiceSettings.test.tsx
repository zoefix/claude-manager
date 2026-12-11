import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { VoiceAccess } from './shell';
import { VoiceSettings } from './VoiceSettings';

let access: VoiceAccess;
let commands: { command: string; payload: unknown }[];

beforeEach(() => {
  access = { microphone: 'notDetermined', accessibility: 'denied', hotkey: 'active' };
  commands = [];
  mockIPC(
    (command, payload) => {
      commands.push({ command, payload });
      if (command === 'voice_permissions') return access;
      if (command === 'voice_request_permission') {
        const { kind } = payload as { kind: 'microphone' | 'accessibility' };
        access = { ...access, [kind]: 'granted' };
        return access;
      }
      return null;
    },
    { shouldMockEvents: true },
  );
});

afterEach(() => {
  clearMocks();
  delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

/** A mock background service with voice input already on. */
async function turnedOn(): Promise<MockConnection> {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { voice } = await connection.client.call('prefs.get', null);
  await connection.client.call('prefs.update', { voice: { ...voice, enabled: true } });
  return connection;
}

async function savedVoice(connection: MockConnection) {
  return (await connection.client.call('prefs.get', null)).voice;
}

describe('voice input settings', () => {
  it('stays off until turned on, then shows every group and asks for Accessibility', async () => {
    pretendPlatform('mac');
    const { user, connection, unmount } = renderWithProviders(<VoiceSettings />);
    const master = await screen.findByRole('switch', { name: '語音輸入' });
    expect(master).not.toBeChecked();
    expect(screen.getByText('按快捷鍵說話，整理成文字填進游標處')).toBeVisible();
    expect(screen.queryByRole('heading', { name: '快捷鍵' })).toBeNull();

    await user.click(master);
    await waitFor(() => expect(master).toBeChecked());
    expect((await savedVoice(connection)).enabled).toBe(true);
    for (const title of [
      '權限',
      '快捷鍵',
      '語音辨識（火山引擎）',
      '潤色（語言模型）',
      '風格',
      '輸出',
    ]) {
      expect(await screen.findByRole('heading', { name: title })).toBeInTheDocument();
    }
    expect(screen.getByText('按 右 Option 開始說話')).toBeVisible();
    expect(commands).toContainEqual({
      command: 'voice_request_permission',
      payload: { kind: 'accessibility' },
    });
    unmount();
  });

  it('asks for the microphone, and offers System Settings once it is refused', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<VoiceSettings />, {
      connection: await turnedOn(),
    });
    // The microphone's row comes first; Accessibility asks with the same word.
    const [grantMicrophone] = await screen.findAllByRole('button', { name: /^授權/ });
    if (!grantMicrophone) throw new Error('no button to allow the microphone');
    await user.click(grantMicrophone);
    expect(commands).toContainEqual({
      command: 'voice_request_permission',
      payload: { kind: 'microphone' },
    });
    expect(await screen.findAllByText('已允許')).not.toHaveLength(0);
    unmount();

    access = { microphone: 'denied', accessibility: 'granted', hotkey: 'active' };
    const again = renderWithProviders(<VoiceSettings />, { connection: await turnedOn() });
    await again.user.click(await screen.findByRole('button', { name: /^開啟系統設定/ }));
    expect(commands).toContainEqual({
      command: 'open_system_settings',
      payload: { pane: 'microphone' },
    });
    again.unmount();
  });

  it('follows the shell when the hotkey needs Accessibility, and when it works again', async () => {
    pretendPlatform('mac');
    access = { microphone: 'granted', accessibility: 'denied', hotkey: 'needsAccessibility' };
    const { unmount } = renderWithProviders(<VoiceSettings />, { connection: await turnedOn() });
    expect(await screen.findByText('快捷鍵要先允許「輔助使用」')).toBeVisible();
    await emit('voice://access', {
      microphone: 'granted',
      accessibility: 'granted',
      hotkey: 'active',
    });
    expect(await screen.findByText('按 右 Option 開始說話')).toBeVisible();
    expect(screen.queryByRole('button', { name: /^授權/ })).toBeNull();
    unmount();
  });

  it('reads what the shell says it cannot name as unknown', async () => {
    pretendPlatform('mac');
    access = { microphone: 'bogus', accessibility: 42, hotkey: 'weird' } as unknown as VoiceAccess;
    const { unmount } = renderWithProviders(<VoiceSettings />, { connection: await turnedOn() });
    expect(await screen.findAllByText('無法確認')).toHaveLength(2);
    expect(screen.getAllByRole('button', { name: /^開啟系統設定/ })).toHaveLength(2);
    expect(screen.getByText('按快捷鍵說話，整理成文字填進游標處')).toBeVisible();
    expect(document.body.textContent).not.toMatch(/bogus|weird|microphoneStates/);
    unmount();
  });

  it('shows the microphone alone on Windows, with its settings page', async () => {
    pretendPlatform('windows');
    access = { microphone: 'unknown', accessibility: 'notNeeded', hotkey: 'active' };
    const { unmount } = renderWithProviders(<VoiceSettings />, { connection: await turnedOn() });
    expect(await screen.findByRole('button', { name: /^開啟 Windows 設定/ })).toBeVisible();
    expect(screen.queryByText('輔助使用')).toBeNull();
    expect(screen.getByText('按 右 Ctrl 開始說話')).toBeVisible();
    expect(document.body.textContent).not.toMatch(/系統設定|⌘|⌥/);
    unmount();
  });

  it('saves a key without ever showing it again', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const field = await screen.findByLabelText('API Key');
    await user.type(field, 'asr-secret-123');
    const row = field.closest('[data-layout]') as HTMLElement;
    await user.click(within(row).getByRole('button', { name: '儲存' }));

    expect(await screen.findByText('已設定')).toBeVisible();
    expect(await connection.client.call('voice.status', null)).toMatchObject({ hasAsrKey: true });
    expect(document.body.innerHTML).not.toContain('asr-secret-123');
    for (const input of document.querySelectorAll('input, textarea')) {
      expect((input as HTMLInputElement).value).not.toContain('asr-secret-123');
    }
    expect(JSON.stringify(await savedVoice(connection))).not.toContain('asr-secret-123');

    // Replacing starts from an empty field.
    await user.click(screen.getByRole('button', { name: '更換' }));
    expect(await screen.findByLabelText('API Key')).toHaveValue('');
    await user.click(screen.getByRole('button', { name: '取消' }));

    await user.click(await screen.findByRole('button', { name: '移除' }));
    const dialog = await screen.findByRole('alertdialog', { name: '要移除「API Key」嗎？' });
    await user.click(within(dialog).getByRole('button', { name: '移除' }));
    expect(await screen.findByLabelText('API Key')).toHaveValue('');
    expect(await connection.client.call('voice.status', null)).toMatchObject({ hasAsrKey: false });
    unmount();
  });

  it('lets go of a saved key in the query cache too', async () => {
    pretendPlatform('mac');
    const { user, queryClient, unmount } = renderWithProviders(<VoiceSettings />, {
      connection: await turnedOn(),
    });
    await user.type(await screen.findByLabelText('API 金鑰'), 'sk-cache-secret{Enter}');
    expect(await screen.findAllByText('已設定')).not.toHaveLength(0);
    await waitFor(() =>
      expect(
        JSON.stringify(
          queryClient
            .getMutationCache()
            .getAll()
            .map((m) => m.state.variables),
        ),
      ).not.toContain('sk-cache-secret'),
    );
    unmount();
  });

  it('refuses a malformed key and sends nothing', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const field = await screen.findByLabelText('API 金鑰');
    await user.type(field, 'sk 123{Enter}');
    expect(await screen.findByText('金鑰不能有空白')).toBeVisible();
    expect(await connection.client.call('voice.status', null)).toMatchObject({ hasLlmKey: false });
    unmount();
  });

  it('records a new hotkey and goes back to the default', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const recorder = await screen.findByRole('button', { name: /^快捷鍵：右 Option/ });
    await user.click(recorder);
    fireEvent.keyDown(recorder, { code: 'ControlLeft', key: 'Control' });
    fireEvent.keyDown(recorder, { code: 'AltRight', key: 'Alt' });
    fireEvent.keyDown(recorder, { code: 'Space', key: ' ' });
    await waitFor(async () =>
      expect((await savedVoice(connection)).hotkey).toEqual({
        kind: 'combo',
        key: 'Space',
        modifiers: ['control', 'option'],
      }),
    );
    expect(recorder).toHaveTextContent('⌃⌥Space');

    await user.click(screen.getByRole('button', { name: '還原預設' }));
    await waitFor(async () =>
      expect((await savedVoice(connection)).hotkey).toEqual({
        kind: 'single',
        key: 'RightOption',
        modifiers: [],
      }),
    );
    unmount();
  });

  it('lets every key through the global hotkey while recording, on every way out', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<VoiceSettings />, {
      connection: await turnedOn(),
    });
    const recorder = await screen.findByRole('button', { name: /^快捷鍵：/ });
    const suspensions = () =>
      commands
        .filter(({ command }) => command === 'voice_suspend_hotkey')
        .map(({ payload }) => (payload as { suspended: boolean }).suspended);
    const startListening = async () => {
      commands = [];
      await user.click(recorder);
      await waitFor(() => expect(suspensions()).toEqual([true]));
    };
    const resumed = () => waitFor(() => expect(suspensions()).toEqual([true, false]));

    // Keys taken.
    await startListening();
    fireEvent.keyDown(recorder, { code: 'F13', key: 'F13' });
    await resumed();
    // Esc.
    await startListening();
    fireEvent.keyDown(recorder, { code: 'Escape', key: 'Escape' });
    await resumed();
    // Leaving the recorder.
    await startListening();
    fireEvent.blur(recorder);
    await resumed();
    // A second press.
    await startListening();
    await user.click(recorder);
    await resumed();
    // A refusal keeps it suspended.
    await startListening();
    fireEvent.keyDown(recorder, { code: 'KeyA', key: 'a' });
    expect(await screen.findByRole('alert')).toBeVisible();
    expect(suspensions()).toEqual([true]);
    // The page going away.
    unmount();
    await resumed();
  });

  it('shows why a field is wrong and saves nothing until it is right', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    // The language model's address: the recognition one waits folded under 進階.
    const address = await screen.findByRole('textbox', { name: '服務位址' });
    await user.type(address, 'http://api.example.com/v1{Enter}');
    expect(await screen.findByText('只有這台電腦上的服務可以用 http://')).toBeVisible();
    expect((await savedVoice(connection)).llm.baseUrl).toBe('');

    await user.clear(address);
    await user.type(address, 'https://api.example.com/v1{Enter}');
    await waitFor(async () =>
      expect((await savedVoice(connection)).llm.baseUrl).toBe('https://api.example.com/v1'),
    );
    expect(screen.queryByText('只有這台電腦上的服務可以用 http://')).toBeNull();
    unmount();
  });

  it('picks the recognition resource, and keeps one it does not know', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    expect((await savedVoice(connection)).asr.resourceId).toBe('volc.seedasr.sauc.duration');
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const resource = await screen.findByRole('button', { name: /豆包流式語音識別 2\.0（小時版）/ });
    await user.click(resource);
    const options = await screen.findAllByRole('option');
    expect(options.map((option) => option.textContent)).toEqual([
      '豆包流式語音識別 2.0（小時版）volc.seedasr.sauc.duration',
      '豆包流式語音識別 2.0（並發版）volc.seedasr.sauc.concurrent',
      '豆包流式語音識別 1.0（小時版）volc.bigasr.sauc.duration',
      '豆包流式語音識別 1.0（並發版）volc.bigasr.sauc.concurrent',
    ]);
    await user.click(screen.getByRole('option', { name: /1\.0（並發版）/ }));
    await waitFor(async () =>
      expect((await savedVoice(connection)).asr.resourceId).toBe('volc.bigasr.sauc.concurrent'),
    );
    unmount();

    const { voice } = await connection.client.call('prefs.get', null);
    await connection.client.call('prefs.update', {
      voice: { ...voice, asr: { ...voice.asr, resourceId: 'volc.custom.asr' } },
    });
    const again = renderWithProviders(<VoiceSettings />, { connection });
    expect(await screen.findByRole('button', { name: /自訂：volc\.custom\.asr/ })).toBeVisible();
    expect((await savedVoice(connection)).asr.resourceId).toBe('volc.custom.asr');
    again.unmount();
  });

  it('opens the console page for API keys in the browser', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const opened: string[] = [];
    connection.host.openExternal = async (url: string) => {
      opened.push(url);
    };
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    expect(await screen.findByText('到火山引擎控制台建立 API Key，貼到這裡')).toBeVisible();
    const link = screen.getByRole('button', {
      name: '開啟火山引擎控制台（在瀏覽器開啟）',
    });
    await user.click(link);
    // By keyboard as well.
    link.focus();
    await user.keyboard('{Enter}');
    expect(opened).toEqual([
      'https://console.volcengine.com/speech/new/setting/apikeys',
      'https://console.volcengine.com/speech/new/setting/apikeys',
    ]);
    expect(document.body.textContent).not.toContain('App ID');
    unmount();
  });

  it('shows why a recognition test failed, reason and hint apart', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    await connection.client.call('voice.setKey', { part: 'asr', key: 'asr-1' });
    const call = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: never) => {
      if (method !== 'voice.test') return call(method as never, params);
      return Promise.resolve({
        ok: false,
        message:
          '這把金鑰沒有開通這個語音辨識資源\n請在火山引擎控制台為這把 API Key 開通「volc.seedasr.sauc.duration」。',
        latencyMs: 120,
      });
    }) as typeof connection.client.call;
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const [testAsr] = await screen.findAllByRole('button', { name: /^測試連線/ });
    if (!testAsr) throw new Error('no test button for recognition');
    await waitFor(() => expect(testAsr).toBeEnabled());
    await user.click(testAsr);
    expect(await screen.findByText('這把金鑰沒有開通這個語音辨識資源')).toBeVisible();
    expect(
      screen.getByText('請在火山引擎控制台為這把 API Key 開通「volc.seedasr.sauc.duration」。'),
    ).toBeVisible();
    unmount();
  });

  it('adds, deletes and restores styles', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });

    await user.click(await screen.findByRole('button', { name: '新增風格' }));
    const name = await screen.findByLabelText('名稱');
    await waitFor(() => expect(name).toHaveFocus());
    expect(name).toHaveValue('新風格');
    await waitFor(async () => expect((await savedVoice(connection)).styles).toHaveLength(4));

    await user.click(screen.getByRole('button', { name: '刪除…' }));
    const dialog = await screen.findByRole('alertdialog', { name: '要刪除「新風格」嗎？' });
    await user.click(within(dialog).getByRole('button', { name: '刪除' }));
    await waitFor(async () => expect((await savedVoice(connection)).styles).toHaveLength(3));
    expect(screen.queryByText('新風格')).toBeNull();

    // A built-in style shows its shipped text and offers nothing to put back…
    await user.click(screen.getByRole('button', { name: /^輕度潤色/ }));
    const prompt = (await screen.findByLabelText('提示詞')) as HTMLTextAreaElement;
    await waitFor(() => expect(prompt.value).toContain('把這段口述稍微整理成通順的文字'));
    expect(screen.queryByRole('button', { name: '還原預設' })).toBeNull();

    // …until it is edited; then it can go back to following the shipped text.
    await user.clear(prompt);
    await user.type(prompt, 'Only fix typos.');
    await user.tab();
    await waitFor(async () =>
      expect((await savedVoice(connection)).styles[1]?.prompt).toBe('Only fix typos.'),
    );
    await user.click(await screen.findByRole('button', { name: '還原預設' }));
    await waitFor(async () => expect((await savedVoice(connection)).styles[1]?.prompt).toBe(''));
    await waitFor(() => expect(prompt.value).toContain('把這段口述稍微整理成通順的文字'));
    expect(screen.queryByRole('button', { name: '還原預設' })).toBeNull();
    await waitFor(() => expect(screen.getByLabelText('名稱')).toHaveFocus());

    // Writing the shipped text back in by hand counts as unedited too.
    const shipped = prompt.value;
    await user.clear(prompt);
    await user.type(prompt, 'x');
    await user.tab();
    await waitFor(async () => expect((await savedVoice(connection)).styles[1]?.prompt).toBe('x'));
    expect(screen.getByRole('button', { name: '還原預設' })).toBeVisible();
    await user.clear(prompt);
    await user.paste(shipped);
    await user.tab();
    await waitFor(async () => expect((await savedVoice(connection)).styles[1]?.prompt).toBe(''));
    expect(screen.queryByRole('button', { name: '還原預設' })).toBeNull();
    unmount();
  });

  it('makes another style the one in use', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    await user.click(await screen.findByRole('button', { name: '使用「原文」' }));
    await waitFor(async () => expect((await savedVoice(connection)).activeStyle).toBe('raw'));
    expect(screen.getByRole('button', { name: '使用「程式提示詞」' })).toBeVisible();
    unmount();
  });

  it('mutes other sound while recording unless switched off', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const mute = await screen.findByRole('switch', { name: '錄音時將其他聲音靜音' });
    expect(mute).toBeChecked();
    expect(mute).toHaveAccessibleDescription('麥克風錄音期間讓這台電腦靜音，錄完恢復成原本的狀態');
    await user.click(mute);
    await waitFor(async () =>
      expect((await savedVoice(connection)).muteWhileRecording).toBe(false),
    );
    await waitFor(() =>
      expect(screen.getByRole('switch', { name: '錄音時將其他聲音靜音' })).not.toBeChecked(),
    );
    unmount();
  });

  it('drops a test result for settings changed while it ran', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    await connection.client.call('voice.setKey', { part: 'asr', key: 'asr-1' });
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    const [testAsr] = await screen.findAllByRole('button', { name: /^測試連線/ });
    if (!testAsr) throw new Error('no test button for recognition');
    await waitFor(() => expect(testAsr).toBeEnabled());
    await user.click(testAsr);
    await user.click(screen.getByRole('button', { name: /豆包流式語音識別 2\.0（小時版）/ }));
    await user.click(await screen.findByRole('option', { name: /2\.0（並發版）/ }));
    await waitFor(async () =>
      expect((await savedVoice(connection)).asr.resourceId).toBe('volc.seedasr.sauc.concurrent'),
    );
    await new Promise((resolve) => setTimeout(resolve, 500));
    expect(screen.queryByText(/^可以使用/)).toBeNull();
    unmount();
  });

  it('labels a polished result with the style it was polished in', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    await connection.client.call('voice.setKey', { part: 'llm', key: 'sk-1' });
    const { voice } = await connection.client.call('prefs.get', null);
    await connection.client.call('prefs.update', {
      voice: { ...voice, llm: { ...voice.llm, model: 'deepseek-chat' } },
    });
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    await user.type(await screen.findByLabelText('範例文字'), '嗯 帮我看一下 这个 bug');
    await user.click(screen.getByRole('button', { name: '潤色' }));
    expect(await screen.findByText(/^程式提示詞 · 潤色花了/)).toBeVisible();

    const trySection = screen.getByRole('heading', { name: '試試看' }).closest('section');
    if (!trySection) throw new Error('no 試試看 group');
    await user.click(within(trySection).getByRole('button', { name: /程式提示詞/ }));
    await user.click(await screen.findByRole('option', { name: '輕度潤色' }));
    expect(screen.getByText(/^程式提示詞 · 潤色花了/)).toBeVisible();
    unmount();
  });

  it('tries polishing and says why the text came back as it was', async () => {
    pretendPlatform('mac');
    const connection = await turnedOn();
    const { user, unmount } = renderWithProviders(<VoiceSettings />, { connection });
    await user.type(await screen.findByLabelText('範例文字'), '嗯 帮我看一下 这个 bug');
    await user.click(screen.getByRole('button', { name: '潤色' }));
    expect(await screen.findByText('未潤色：還沒設定好模型或金鑰')).toBeVisible();
    unmount();
  });
});
