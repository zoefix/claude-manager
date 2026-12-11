import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { I18nextProvider } from 'react-i18next';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { IDLE_STATE, type VoiceState } from '@/features/voice/voiceState';
import { i18n } from '@/i18n';
import { Capsule, CapsuleView } from './Capsule';
import { faceOf, isCard, leavingOf } from './capsuleModel';
import {
  ACTION_EVENT,
  askShell,
  onCapsuleShown,
  onCapsuleState,
  SHOWN_EVENT,
  STATE_EVENT,
} from './capsuleShell';

const session = (patch: Partial<VoiceState>): VoiceState => ({
  ...IDLE_STATE,
  session: 's1',
  target: 'app',
  ...patch,
});

function show(state: VoiceState | null) {
  void i18n.changeLanguage('zh-TW');
  const onAction = vi.fn();
  const view = render(
    <I18nextProvider i18n={i18n}>
      <CapsuleView model={{ state }} onAction={onAction} />
    </I18nextProvider>,
  );
  return { ...view, onAction };
}

function push(detail: unknown) {
  act(() => {
    window.__cmVoiceState = detail;
    window.dispatchEvent(new CustomEvent(STATE_EVENT, { detail }));
  });
}

afterEach(() => {
  delete window.__cmVoiceState;
});

describe('the capsule', () => {
  it('shows nothing while idle', () => {
    expect(show(null).container).toBeEmptyDOMElement();
    expect(show(IDLE_STATE).container).toBeEmptyDOMElement();
  });

  it('keeps room for the voice and shows the time and how to cancel while recording', () => {
    const { container } = show(session({ phase: 'recording', level: 0.5, elapsedMs: 7_400 }));
    expect(screen.getByRole('region', { name: '語音輸入' })).toHaveAttribute(
      'data-phase',
      'recording',
    );
    expect(screen.getByText('0:07')).toBeInTheDocument();
    expect(screen.getByText('Esc 取消')).toBeInTheDocument();
    expect(container.querySelector('[data-tone="live"]')).toBeInTheDocument();
    expect(container.querySelector('.wave')).toBeInTheDocument();
  });

  it('shows the words as they are recognized, then as they are polished', () => {
    const { rerender } = show(session({ phase: 'transcribing', text: '幫我把 hook' }));
    expect(screen.getByText('幫我把 hook')).toBeInTheDocument();
    expect(screen.getByText('辨識中')).toBeInTheDocument();
    rerender(
      <I18nextProvider i18n={i18n}>
        <CapsuleView
          model={{ state: session({ phase: 'polishing', text: '把 hook\n改成非同步' }) }}
          onAction={() => {}}
        />
      </I18nextProvider>,
    );
    expect(screen.getByText('把 hook 改成非同步')).toBeInTheDocument();
    expect(screen.getByText('潤色中')).toBeInTheDocument();
  });

  it('says what it is doing before any words come', () => {
    show(session({ phase: 'transcribing', text: null }));
    expect(screen.getByText('辨識中')).toBeInTheDocument();
  });

  it('confirms the paste, and says why the words were not polished', () => {
    show(session({ phase: 'done', text: 'x', isPolished: false, polishError: 'timeout' }));
    expect(screen.getByText('已貼上')).toBeInTheDocument();
    expect(screen.getByText('未潤色：服務太久沒有回應')).toBeInTheDocument();
  });

  it('says nothing of polishing for the 原文 style, which never polishes', () => {
    show(session({ phase: 'done', text: 'x', isPolished: false, polishError: null }));
    expect(screen.getByText('已貼上')).toBeInTheDocument();
    expect(screen.queryByText(/未潤色/)).toBeNull();
  });

  it('reads a polish error it does not know as the service’s', () => {
    show(session({ phase: 'done', text: 'x', isPolished: false, polishError: 'cosmicRays' }));
    expect(screen.getByText('未潤色：服務回報錯誤')).toBeInTheDocument();
  });

  it('turns into a card with the words, Copy and Close when the paste failed', async () => {
    const { onAction } = show(
      session({
        phase: 'failed',
        text: '把 hook 改成非同步',
        failure: { reason: 'secure_input', code: null, message: null, params: {} },
      }),
    );
    expect(
      screen.getByRole('alertdialog', { name: '目標是密碼欄位，沒有貼上' }),
    ).toBeInTheDocument();
    expect(screen.getByText('把 hook 改成非同步')).toBeInTheDocument();
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: '複製' }));
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(onAction.mock.calls).toEqual([['copy'], ['dismiss']]);
  });

  it('says a failure with nothing to keep in the pill, from the error catalog', () => {
    show(
      session({
        phase: 'failed',
        failure: {
          reason: 'service',
          code: 'voice_unreachable',
          message: 'connect failed',
          params: { part: 'asr' },
        },
      }),
    );
    expect(screen.getByRole('region', { name: '語音輸入' })).toHaveAttribute(
      'data-phase',
      'failed',
    );
    expect(screen.getByText('連不上語音輸入服務')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('names a failure it cannot read plainly', () => {
    show(session({ phase: 'failed', failure: null }));
    expect(screen.getByText('語音輸入失敗')).toBeInTheDocument();
  });

  it('follows what the shell pushes, starting with what it pushed before the page loaded', () => {
    void i18n.changeLanguage('zh-TW');
    window.__cmVoiceState = session({ phase: 'transcribing', text: '先到的' });
    render(
      <I18nextProvider i18n={i18n}>
        <Capsule />
      </I18nextProvider>,
    );
    expect(screen.getByText('先到的')).toBeInTheDocument();
    push(session({ phase: 'done', text: 'x', isPolished: true }));
    expect(screen.getByText('已貼上')).toBeInTheDocument();
    push({ phase: 'nonsense' });
    expect(screen.getByText('已貼上')).toBeInTheDocument();
    push(IDLE_STATE);
    expect(screen.queryByText('已貼上')).toBeNull();
  });
});

describe('the capsule’s side of the shell', () => {
  it('skips what it cannot read', () => {
    const heard: VoiceState[] = [];
    const stop = onCapsuleState((state) => heard.push(state));
    push('garbage');
    push({ phase: 'recording', level: 2 });
    stop();
    push({ phase: 'done' });
    expect(heard.map((state) => [state.phase, state.level])).toEqual([['recording', 1]]);
  });

  it('draws outside the shell, and follows the shell showing and hiding the window', () => {
    const heard: boolean[] = [];
    const stop = onCapsuleShown((isShown) => heard.push(isShown));
    window.dispatchEvent(new CustomEvent(SHOWN_EVENT, { detail: false }));
    window.dispatchEvent(new CustomEvent(SHOWN_EVENT, { detail: 'yes' }));
    window.dispatchEvent(new CustomEvent(SHOWN_EVENT, { detail: true }));
    stop();
    window.dispatchEvent(new CustomEvent(SHOWN_EVENT, { detail: false }));
    expect(heard).toEqual([true, false, false, true]);
  });

  it('asks for its actions with an event outside the shell', () => {
    const asked: unknown[] = [];
    const listener = (event: Event) => asked.push((event as CustomEvent).detail);
    window.addEventListener(ACTION_EVENT, listener);
    askShell('copy');
    window.removeEventListener(ACTION_EVENT, listener);
    expect(asked).toEqual(['copy']);
  });
});

describe('the capsule’s faces', () => {
  it('keeps one face through recognizing, polishing and filling in', () => {
    const faces = (['transcribing', 'polishing', 'inserting'] as const).map((phase) =>
      faceOf(session({ phase })),
    );
    expect(faces).toEqual(['working', 'working', 'working']);
    expect(faceOf(session({ phase: 'recording' }))).toBe('listening');
    expect(faceOf(IDLE_STATE)).toBeNull();
  });

  it('turns into a card only for words that would be lost', () => {
    const failed = session({ phase: 'failed', failure: null });
    expect(isCard({ ...failed, text: '把 hook' })).toBe(true);
    expect(isCard({ ...failed, text: '  \n ' })).toBe(false);
    expect(isCard(failed)).toBe(false);
  });

  it('is gone before the shell hides the window, and the card waits to be answered', () => {
    const gone = (state: VoiceState) => {
      const leaving = leavingOf(state);
      return leaving ? leaving.delay + leaving.duration : null;
    };
    expect(gone(session({ phase: 'done' }))).toBeLessThan(1_200);
    expect(gone(session({ phase: 'cancelled' }))).toBeLessThan(600);
    expect(gone(session({ phase: 'failed', failure: null }))).toBeLessThan(2_500);
    expect(gone(session({ phase: 'failed', text: 'x', failure: null }))).toBeNull();
    expect(gone(session({ phase: 'polishing' }))).toBeNull();
  });
});
