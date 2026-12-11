import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { HotkeyRecorder, type KeyCapture } from './HotkeyRecorder';

function setup(onCapture: (capture: KeyCapture) => string | null = () => null) {
  const capture = vi.fn(onCapture);
  const listening = vi.fn();
  const view = render(
    <HotkeyRecorder
      aria-label="快捷鍵：右 Option"
      value={[{ text: '右 ⌥', spoken: '右 Option' }]}
      held={(codes) => codes.map((code) => ({ text: code, spoken: `${code} held` }))}
      prompt="按下新的快捷鍵"
      cancelHint="Esc 取消"
      onCapture={capture}
      onListeningChange={listening}
    />,
  );
  const button = screen.getByRole('button', { name: '快捷鍵：右 Option' });
  fireEvent.click(button);
  return { button, capture, listening, unmount: view.unmount };
}

const down = (target: HTMLElement, code: string) => fireEvent.keyDown(target, { code, key: code });
const up = (target: HTMLElement, code: string) => fireEvent.keyUp(target, { code, key: code });

describe('the hotkey recorder', () => {
  it('shows what is set until pressed, then listens', () => {
    const { button } = setup();
    expect(button).toHaveAccessibleName('按下新的快捷鍵');
    expect(button).toHaveTextContent('按下新的快捷鍵');
    expect(button).toHaveTextContent('Esc 取消');
  });

  it('takes a lone modifier once it is let go, by its side', () => {
    const { button, capture } = setup();
    down(button, 'AltRight');
    expect(capture).not.toHaveBeenCalled();
    expect(button).toHaveTextContent('AltRight');
    up(button, 'AltRight');
    expect(capture).toHaveBeenCalledWith({ key: null, modifiers: ['AltRight'] });
    expect(button).toHaveAccessibleName('快捷鍵：右 Option');
  });

  it('tells the left and right keys apart', () => {
    const { button, capture } = setup();
    down(button, 'ShiftLeft');
    up(button, 'ShiftLeft');
    expect(capture).toHaveBeenLastCalledWith({ key: null, modifiers: ['ShiftLeft'] });
    fireEvent.click(button);
    down(button, 'MetaRight');
    up(button, 'MetaRight');
    expect(capture).toHaveBeenLastCalledWith({ key: null, modifiers: ['MetaRight'] });
  });

  it('takes modifiers held with a key as a combination at the key', () => {
    const { button, capture } = setup();
    down(button, 'ControlLeft');
    down(button, 'AltLeft');
    down(button, 'Space');
    expect(capture).toHaveBeenCalledOnce();
    expect(capture).toHaveBeenCalledWith({ key: 'Space', modifiers: ['ControlLeft', 'AltLeft'] });
    // Letting go afterwards adds nothing.
    up(button, 'Space');
    up(button, 'AltLeft');
    up(button, 'ControlLeft');
    expect(capture).toHaveBeenCalledOnce();
  });

  it('takes a lone key that is not a modifier, such as F13', () => {
    const { button, capture } = setup();
    down(button, 'F13');
    expect(capture).toHaveBeenCalledWith({ key: 'F13', modifiers: [] });
  });

  it('passes every modifier pressed together when they are let go without a key', () => {
    const { button, capture } = setup((pressed) =>
      pressed.key === null && pressed.modifiers.length > 1 ? 'needs a key' : null,
    );
    down(button, 'MetaLeft');
    down(button, 'ShiftLeft');
    up(button, 'ShiftLeft');
    expect(capture).not.toHaveBeenCalled();
    up(button, 'MetaLeft');
    expect(capture).toHaveBeenCalledWith({ key: null, modifiers: ['MetaLeft', 'ShiftLeft'] });
    expect(screen.getByRole('alert')).toHaveTextContent('needs a key');
    // Still listening for a better try.
    expect(button).toHaveAccessibleName('按下新的快捷鍵');
  });

  it('keeps listening after a refusal and takes the next try', () => {
    const { button, capture } = setup((pressed) =>
      pressed.key === 'KeyA' ? 'blocks typing' : null,
    );
    down(button, 'KeyA');
    expect(screen.getByRole('alert')).toHaveTextContent('blocks typing');
    down(button, 'F14');
    expect(capture).toHaveBeenLastCalledWith({ key: 'F14', modifiers: [] });
    expect(screen.queryByRole('alert')).toBeNull();
    expect(button).toHaveAccessibleName('快捷鍵：右 Option');
  });

  it('gives up on Esc, on leaving it, and on a second press', () => {
    const { button, capture } = setup();
    down(button, 'Escape');
    expect(capture).not.toHaveBeenCalled();
    expect(button).toHaveAccessibleName('快捷鍵：右 Option');

    fireEvent.click(button);
    fireEvent.blur(button);
    expect(button).toHaveAccessibleName('快捷鍵：右 Option');

    fireEvent.click(button);
    fireEvent.click(button);
    expect(button).toHaveAccessibleName('快捷鍵：右 Option');
    expect(capture).not.toHaveBeenCalled();
  });

  it('keeps keys from doing anything else while it listens', () => {
    const { button } = setup();
    const tab = fireEvent.keyDown(button, { code: 'Tab', key: 'Tab' });
    expect(tab).toBe(false);
  });

  it('ignores held keys repeating', () => {
    const { button, capture } = setup();
    fireEvent.keyDown(button, { code: 'F13', key: 'F13', repeat: true });
    expect(capture).not.toHaveBeenCalled();
  });

  it('says when it starts and stops listening, however it stops', () => {
    const { button, listening, unmount } = setup((pressed) =>
      pressed.key === 'KeyA' ? 'blocks typing' : null,
    );
    expect(listening.mock.calls).toEqual([[true]]);
    down(button, 'KeyA');
    expect(listening.mock.calls).toEqual([[true]]);
    down(button, 'F13');
    expect(listening.mock.calls).toEqual([[true], [false]]);

    for (const leave of [
      () => down(button, 'Escape'),
      () => fireEvent.blur(button),
      () => fireEvent.click(button),
    ]) {
      listening.mockClear();
      fireEvent.click(button);
      leave();
      expect(listening.mock.calls).toEqual([[true], [false]]);
    }

    listening.mockClear();
    fireEvent.click(button);
    unmount();
    expect(listening.mock.calls).toEqual([[true], [false]]);
  });

  it('tells a screen reader what it waits for and which keys are held', () => {
    const { button } = setup();
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('按下新的快捷鍵');
    down(button, 'ControlLeft');
    down(button, 'ShiftRight');
    expect(status).toHaveTextContent('ControlLeft held ShiftRight held');
    up(button, 'ShiftRight');
    expect(status).toHaveTextContent('ControlLeft held');
    down(button, 'F13');
    expect(status).toBeEmptyDOMElement();
  });
});
