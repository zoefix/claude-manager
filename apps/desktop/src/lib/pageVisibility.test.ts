import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { INACTIVE, markUnseenPage, UNSEEN, usePageSeen } from './pageVisibility';

function setFocused(isFocused: boolean) {
  vi.spyOn(document, 'hasFocus').mockReturnValue(isFocused);
  window.dispatchEvent(new FocusEvent(isFocused ? 'focus' : 'blur'));
}

function setHidden(isHidden: boolean) {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(isHidden ? 'hidden' : 'visible');
  document.dispatchEvent(new Event('visibilitychange'));
}

const root = document.createElement('div');
const marks = () => ({ unseen: root.hasAttribute(UNSEEN), inactive: root.hasAttribute(INACTIVE) });

afterEach(() => {
  root.removeAttribute(UNSEEN);
  root.removeAttribute(INACTIVE);
  vi.restoreAllMocks();
});

describe('markUnseenPage', () => {
  it('keeps a window behind another app seen, and only marks it inactive', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const stop = markUnseenPage(root);
    expect(marks()).toEqual({ unseen: false, inactive: false });
    setFocused(false);
    expect(marks()).toEqual({ unseen: false, inactive: true });
    setFocused(true);
    expect(marks()).toEqual({ unseen: false, inactive: false });
    stop();
  });

  it('marks the root unseen and inactive while the window is hidden', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const stop = markUnseenPage(root);
    setHidden(true);
    expect(marks()).toEqual({ unseen: true, inactive: true });
    setHidden(false);
    expect(marks()).toEqual({ unseen: false, inactive: false });
    stop();
  });

  it('starts inactive but seen in a window that is already behind another', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const stop = markUnseenPage(root);
    expect(marks()).toEqual({ unseen: false, inactive: true });
    stop();
  });

  it('follows nothing once stopped', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    markUnseenPage(root)();
    setFocused(false);
    setHidden(true);
    expect(marks()).toEqual({ unseen: false, inactive: false });
  });
});

describe('usePageSeen', () => {
  it('stays seen behind another app and turns unseen only while hidden', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const { result } = renderHook(() => usePageSeen());
    expect(result.current).toBe(true);
    act(() => setFocused(false));
    expect(result.current).toBe(true);
    act(() => setHidden(true));
    expect(result.current).toBe(false);
    act(() => setHidden(false));
    expect(result.current).toBe(true);
  });
});
