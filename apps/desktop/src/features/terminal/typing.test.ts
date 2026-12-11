import { describe, expect, it, vi } from 'vitest';
import { isTypingKey, onTypedText } from './typing';

const key = (type: string, init: KeyboardEventInit) => new KeyboardEvent(type, init);

describe('what counts as typing in a terminal', () => {
  it('is a key going to the program, sent by xterm or by the app', () => {
    expect(isTypingKey(key('keydown', { key: 'a' }), 'terminal')).toBe(true);
    expect(isTypingKey(key('keydown', { key: 'Enter' }), 'terminal')).toBe(true);
    expect(isTypingKey(key('keydown', { key: 'c', ctrlKey: true }), 'terminal')).toBe(true);
    expect(isTypingKey(key('keydown', { key: 'Enter', shiftKey: true }), { send: '\x1b\r' })).toBe(
      true,
    );
  });

  it('is not the app’s shortcuts, a copy, a modifier alone, or a key released', () => {
    expect(isTypingKey(key('keydown', { key: 't', metaKey: true }), 'app')).toBe(false);
    expect(isTypingKey(key('keydown', { key: 'c', metaKey: true }), 'copy')).toBe(false);
    for (const modifier of ['Shift', 'Control', 'Alt', 'Meta', 'CapsLock']) {
      expect(isTypingKey(key('keydown', { key: modifier }), 'terminal'), modifier).toBe(false);
    }
    expect(isTypingKey(key('keyup', { key: 'a' }), 'terminal')).toBe(false);
    expect(isTypingKey(key('keypress', { key: 'a' }), 'terminal')).toBe(false);
  });

  it('waits for an input method’s committed text, not the keys that compose it', () => {
    expect(isTypingKey(key('keydown', { key: 'Process', isComposing: true }), 'terminal')).toBe(
      false,
    );
    expect(isTypingKey(key('keydown', { key: 'a', keyCode: 229 }), 'terminal')).toBe(false);
  });

  it('hears a paste and a committed text before the terminal does', () => {
    const element = document.createElement('div');
    const textarea = document.createElement('textarea');
    element.append(textarea);
    const heard: string[] = [];
    const typed = vi.fn(() => heard.push('typing'));
    const stop = onTypedText(element, typed);
    textarea.addEventListener('paste', () => heard.push('terminal'));
    textarea.dispatchEvent(new Event('paste', { bubbles: true }));
    textarea.dispatchEvent(new Event('compositionend', { bubbles: true }));
    for (const other of ['mousemove', 'mousedown', 'wheel', 'focus', 'input']) {
      textarea.dispatchEvent(new Event(other, { bubbles: true }));
    }
    expect(heard).toEqual(['typing', 'terminal', 'typing']);
    stop();
    textarea.dispatchEvent(new Event('paste', { bubbles: true }));
    expect(typed).toHaveBeenCalledTimes(2);
  });
});
