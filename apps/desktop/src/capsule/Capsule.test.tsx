import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { I18nextProvider } from 'react-i18next';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { IDLE_STATE, type VoiceState } from '@/features/voice/voiceState';
import { i18n } from '@/i18n';
import { Capsule, CapsuleView } from './Capsule';
import { EMPTY_CAPSULE, nextCapsule, WAVE_BARS } from './capsuleModel';
import { ACTION_EVENT, askShell, onCapsuleState, STATE_EVENT } from './capsuleShell';

const session = (patch: Partial<VoiceState>): VoiceState => ({
  ...IDLE_STATE,
  session: 's1',
  target: 'app',
  ...patch,
});

function show(state: VoiceState | null, levels: readonly number[] = []) {
  void i18n.changeLanguage('zh-TW');
  const onAction = vi.fn();
  const view = render(
    <I18nextProvider i18n={i18n}>
      <CapsuleView model={{ state, levels }} onAction={onAction} />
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

  it('draws the voice, the time and how to cancel while recording', () => {
    const { container } = show(
      session({ phase: 'recording', level: 0.5, elapsedMs: 7_400 }),
      [0.2, 0.5],
    );
    expect(screen.getByRole('region', { name: '語音輸入' })).toHaveAttribute(
      'data-phase',
      'recording',
    );
    expect(screen.getByText('0:07')).toBeInTheDocument();
    expect(screen.getByText('Esc 取消')).toBeInTheDocument();
    const bars = container.querySelectorAll('[aria-hidden="true"] > span');
    expect(bars).toHaveLength(WAVE_BARS);
  });

  it('shows the words as they are recognized, then as they are polished', () => {
    const { rerender } = show(session({ phase: 'transcribing', text: '幫我把 hook' }));
    expect(screen.getByText('幫我把 hook')).toBeInTheDocument();
    expect(screen.getByText('辨識中')).toBeInTheDocument();
    rerender(
      <I18nextProvider i18n={i18n}>
        <CapsuleView
          model={{
            state: session({ phase: 'polishing', text: '把 hook\n改成非同步' }),
            levels: [],
          }}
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

  it('asks for its actions with an event outside the shell', () => {
    const asked: unknown[] = [];
    const listener = (event: Event) => asked.push((event as CustomEvent).detail);
    window.addEventListener(ACTION_EVENT, listener);
    askShell('copy');
    window.removeEventListener(ACTION_EVENT, listener);
    expect(asked).toEqual(['copy']);
  });

  it('keeps the recent levels of one recording, and starts over with the next', () => {
    let model = EMPTY_CAPSULE;
    for (let index = 0; index < WAVE_BARS + 5; index += 1) {
      model = nextCapsule(model, session({ phase: 'recording', level: index / 100 }));
    }
    expect(model.levels).toHaveLength(WAVE_BARS);
    expect(model.levels.at(-1)).toBe((WAVE_BARS + 4) / 100);
    model = nextCapsule(model, session({ phase: 'transcribing' }));
    expect(model.levels).toHaveLength(WAVE_BARS);
    model = nextCapsule(model, session({ session: 's2', phase: 'recording', level: 0.3 }));
    expect(model.levels).toEqual([0.3]);
  });
});
