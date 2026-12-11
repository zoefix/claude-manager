import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { useLayoutEffect, useRef, useState } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { VoiceMic } from './VoiceMic';
import { enableVoice, type FakeVoice, fakeVoice, resetVoice } from './voiceTestKit';

const KEY = 'tab-a';

/** A message box as the Composer keeps one: its text in state, the caret set after it changes. */
function Box({ draftKey = KEY, initial = '' }: { draftKey?: string; initial?: string }) {
  const [text, setText] = useState(initial);
  const field = useRef<HTMLTextAreaElement>(null);
  const caret = useRef<number | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the caret moves once the text changed.
  useLayoutEffect(() => {
    if (caret.current !== null) field.current?.setSelectionRange(caret.current, caret.current);
    caret.current = null;
  }, [text]);
  return (
    <div data-field-row>
      <textarea
        ref={field}
        aria-label={`box ${draftKey}`}
        value={text}
        maxLength={200}
        onChange={(event) => setText(event.target.value)}
      />
      <VoiceMic
        draftKey={draftKey}
        field={field}
        onPut={(next) => {
          caret.current = next.caret;
          setText(next.text);
        }}
      />
    </div>
  );
}

let connection: MockConnection;
let voice: FakeVoice;

beforeEach(async () => {
  toastQueue.clear();
  connection = createMockConnection({ live: false, latency: 0 });
  voice = fakeVoice();
});

afterEach(() => {
  resetVoice();
});

async function renderBox(ui = <Box />, isEnabled = true) {
  if (isEnabled) await enableVoice(connection);
  const view = renderWithProviders(ui, { connection });
  await screen.findAllByRole('textbox');
  if (isEnabled) await screen.findAllByRole('button', { name: /語音輸入|麥克風未授權/ });
  return view;
}

const mic = (name: string) => screen.getByRole('button', { name });

describe('VoiceMic', () => {
  it('stays away while voice input is off', async () => {
    await renderBox(<Box />, false);
    await screen.findByRole('textbox', { name: `box ${KEY}` });
    await act(async () => {});
    expect(screen.queryByRole('button', { name: '語音輸入' })).toBeNull();
  });

  it('starts a session into its own box', async () => {
    const { user } = await renderBox();
    await user.click(await screen.findByRole('button', { name: '語音輸入' }));
    expect(voice.bridge.toggle).toHaveBeenCalledWith(KEY);
  });

  it('shows the level while recording, and stops on a second press', async () => {
    const { user, container } = await renderBox();
    await user.click(mic('語音輸入'));
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: KEY, level: 0.6 });
    const stop = mic('停止並潤色');
    expect(container.querySelector('[data-look="recording"]')).not.toBeNull();
    expect(stop.querySelectorAll('span span span')).toHaveLength(4);
    expect(screen.getByText('聆聽中')).toBeInTheDocument();
    await user.click(stop);
    expect(voice.bridge.toggle).toHaveBeenCalledTimes(2);
  });

  it('waits while the words are worked on, the box size unchanged', async () => {
    const { container } = await renderBox();
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: KEY });
    voice.state({ session: 's1', phase: 'polishing', target: 'composer', tab: KEY, text: '整理' });
    expect(mic('正在整理')).toBeInTheDocument();
    expect(container.querySelector('[data-look="working"] svg[data-size="small"]')).not.toBeNull();
    expect(screen.getByText('潤色中')).toBeInTheDocument();
    expect(screen.getByText('整理')).toBeInTheDocument();
  });

  it('cancels on Esc before anything else hears it', async () => {
    await renderBox();
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: KEY });
    const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    act(() => {
      document.body.dispatchEvent(esc);
    });
    expect(voice.bridge.cancel).toHaveBeenCalledTimes(1);
    expect(esc.defaultPrevented).toBe(true);
  });

  it('is not pressed while a session goes into another app', async () => {
    await renderBox();
    voice.state({ session: 's1', phase: 'recording', target: 'app' });
    expect(mic('語音輸入進行中')).toBeDisabled();
    expect(screen.queryByText('聆聽中')).toBeNull();
  });

  it('asks for the microphone when it is refused', async () => {
    resetVoice();
    voice = fakeVoice({ microphone: 'denied' });
    const { user } = await renderBox();
    await user.click(await screen.findByRole('button', { name: '麥克風未授權' }));
    expect(voice.bridge.requestMicrophone).toHaveBeenCalledTimes(1);
    expect(voice.bridge.toggle).not.toHaveBeenCalled();
  });
});

describe('dictated text', () => {
  it('goes in at the caret of the box that started it, unsent', async () => {
    await renderBox(<Box initial="please" />);
    const field = screen.getByRole<HTMLTextAreaElement>('textbox', { name: `box ${KEY}` });
    field.setSelectionRange(6, 6);
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: KEY });
    voice.insert({ session: 's1', text: 'fix the build', tab: KEY });
    await waitFor(() => expect(field.value).toBe('please fix the build'));
    expect(field.selectionStart).toBe(20);
    expect(document.activeElement).toBe(field);
  });

  it('goes to the box that had the caret when the hotkey started it', async () => {
    await renderBox(
      <>
        <Box draftKey="one" />
        <Box draftKey="two" />
      </>,
    );
    const two = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'box two' });
    fireEvent.focus(two);
    two.focus();
    voice.state({ session: 's2', phase: 'recording', target: 'composer', tab: null });
    voice.insert({ session: 's2', text: '你好', tab: null });
    await waitFor(() => expect(two.value).toBe('你好'));
    expect(screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'box one' }).value).toBe('');
  });

  it('offers a copy when no box can take it', async () => {
    await renderBox(<Box initial={'x'.repeat(195)} />);
    voice.state({ session: 's3', phase: 'recording', target: 'composer', tab: KEY });
    voice.insert({ session: 's3', text: 'too many words here', tab: KEY });
    expect(await screen.findByText('內容太長，放不進輸入框')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '複製' })).toBeInTheDocument();
  });

  it('says what went wrong with a session into the box', async () => {
    await renderBox();
    voice.state({ session: 's4', phase: 'recording', target: 'composer', tab: KEY });
    voice.state({
      session: 's4',
      phase: 'failed',
      target: 'composer',
      tab: KEY,
      failure: { reason: 'service', code: 'voice_not_configured', message: 'x', params: {} },
    });
    expect(await screen.findByText('語音輸入還沒設定好')).toBeInTheDocument();
  });
});
