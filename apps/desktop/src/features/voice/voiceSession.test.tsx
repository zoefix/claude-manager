import { act, screen, waitFor } from '@testing-library/react';
import { useLayoutEffect, useRef, useState } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { forgetDraft, readDraft } from '@/features/claudeChat/draft/draftStore';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { VoiceMic } from './VoiceMic';
import { VoiceWindow } from './VoiceWindow';
import { useVoiceSession } from './voiceSession';
import { enableVoice, type FakeVoice, fakeVoice, resetVoice } from './voiceTestKit';

/** A message box as the Composer keeps one: its text in state, the caret set after it changes. */
function Box({ draftKey }: { draftKey: string }) {
  const [text, setText] = useState('');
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

let showTabs: (keys: string[]) => void = () => {};

/** The window: the voice layer at its root and the boxes of the tabs that are shown. */
function Window({ initial }: { initial: string[] }) {
  const [keys, setKeys] = useState(initial);
  showTabs = (next) => act(() => setKeys(next));
  return (
    <>
      {keys.map((key) => (
        <Box key={key} draftKey={key} />
      ))}
      <VoiceWindow />
    </>
  );
}

let connection: MockConnection;
let voice: FakeVoice;

beforeEach(() => {
  toastQueue.clear();
  connection = createMockConnection({ live: false, latency: 0 });
  voice = fakeVoice();
  for (const key of ['A', 'B']) forgetDraft(key);
});

afterEach(() => {
  resetVoice();
  connection.dispose();
});

async function renderWindow(initial: string[]) {
  await enableVoice(connection);
  const view = renderWithProviders(<Window initial={initial} />, { connection });
  if (initial.length > 0) await screen.findAllByRole('button', { name: '語音輸入' });
  else await act(async () => {});
  return view;
}

const box = (key: string) =>
  screen.getByRole<HTMLTextAreaElement>('textbox', { name: `box ${key}` });

describe('the box a session belongs to', () => {
  it('is not the last pressed one for a later session the hotkey starts elsewhere', async () => {
    const { user } = await renderWindow(['A', 'B']);
    const micA = () =>
      screen.getAllByRole('button', { name: /語音輸入|停止並潤色/ })[0] as HTMLElement;
    await user.click(micA());
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: 'A' });
    expect(useVoiceSession.getState().owner).toBe('A');
    await user.click(screen.getByRole('button', { name: '停止並潤色' }));
    voice.state({ session: 's1', phase: 'done', target: 'composer' });
    voice.state({ session: null, phase: 'idle' });
    box('B').focus();
    voice.state({ session: 's2', phase: 'recording', target: 'composer', tab: null });
    expect(useVoiceSession.getState().owner).toBe('B');
    voice.insert({ session: 's2', text: '你好', tab: null });
    await waitFor(() => expect(box('B').value).toBe('你好'));
    expect(box('A').value).toBe('');
  });

  it('keeps its words when its tab is no longer shown, instead of filling the shown one', async () => {
    await renderWindow(['A']);
    box('A').focus();
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: 'A' });
    showTabs(['B']);
    box('B').focus();
    voice.insert({ session: 's1', text: 'fix the build', tab: 'A' });
    expect(box('B').value).toBe('');
    expect(readDraft('A').text).toBe('fix the build');
    expect(await screen.findByText('已放進原本那個分頁的輸入框')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '複製' })).toBeInTheDocument();
  });

  it('takes the focus from nobody who is typing elsewhere', async () => {
    await renderWindow(['A', 'B']);
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: 'A' });
    box('B').focus();
    voice.insert({ session: 's1', text: 'later', tab: 'A' });
    await waitFor(() => expect(box('A').value).toBe('later'));
    expect(document.activeElement).toBe(box('B'));
  });

  it('cancels on Esc while its box is not shown, before Claude’s turn hears it', async () => {
    await renderWindow(['A']);
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: 'A' });
    showTabs(['B']);
    const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    act(() => {
      box('B').dispatchEvent(esc);
    });
    expect(voice.bridge.cancel).toHaveBeenCalledTimes(1);
    expect(esc.defaultPrevented).toBe(true);
    voice.state({ session: 's1', phase: 'cancelled', target: 'composer', tab: 'A' });
    const later = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    act(() => {
      box('B').dispatchEvent(later);
    });
    expect(later.defaultPrevented).toBe(false);
  });
});

describe('a session with no box on the page', () => {
  it('is shown at the window’s edge, and its words are offered to copy', async () => {
    await renderWindow([]);
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: null, level: 0.4 });
    expect(await screen.findByText('聆聽中')).toBeInTheDocument();
    expect(document.querySelector('[data-placement="window"]')).not.toBeNull();
    voice.state({ session: 's1', phase: 'polishing', target: 'composer', text: '整理中的字' });
    expect(screen.getByText('整理中的字')).toBeInTheDocument();
    voice.insert({ session: 's1', text: '整理好的字', tab: null });
    expect(await screen.findByText('沒有可以填入的輸入框')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '複製' })).toBeInTheDocument();
    voice.state({ session: 's1', phase: 'done', target: 'composer' });
    expect(document.querySelector('[data-placement="window"]')).toBeNull();
  });

  it('is not shown at the edge while its box shows it', async () => {
    await renderWindow(['A']);
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: 'A' });
    expect(await screen.findByText('聆聽中')).toBeInTheDocument();
    expect(document.querySelector('[data-placement="window"]')).toBeNull();
    expect(document.querySelector('[data-placement="box"]')).not.toBeNull();
  });
});

describe('what the session says', () => {
  it('warns of polishing that failed, in words, and not of the 原文 style', async () => {
    await renderWindow(['A']);
    voice.state({ session: 's1', phase: 'recording', target: 'composer', tab: 'A' });
    voice.state({ session: 's1', phase: 'done', target: 'composer', isPolished: false });
    await act(async () => {});
    expect(screen.queryByText('已填入辨識原文，未潤色')).toBeNull();
    voice.state({ session: 's2', phase: 'recording', target: 'composer', tab: 'A' });
    voice.state({
      session: 's2',
      phase: 'done',
      target: 'composer',
      isPolished: false,
      polishError: 'timeout',
    });
    expect(await screen.findByText('已填入辨識原文，未潤色')).toBeInTheDocument();
    expect(screen.getByText('服務太久沒有回應')).toBeInTheDocument();
  });

  it('reads the microphone permission again when the window comes back', async () => {
    await renderWindow(['A']);
    await waitFor(() => expect(voice.bridge.access).toHaveBeenCalled());
    const before = voice.bridge.access.mock.calls.length;
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    await waitFor(() => expect(voice.bridge.access.mock.calls.length).toBe(before + 1));
  });
});
