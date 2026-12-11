import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useNow } from './useNow';

function setHidden(isHidden: boolean) {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(isHidden ? 'hidden' : 'visible');
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'));
  });
}

function setFocused(isFocused: boolean) {
  vi.spyOn(document, 'hasFocus').mockReturnValue(isFocused);
  act(() => {
    window.dispatchEvent(new FocusEvent(isFocused ? 'focus' : 'blur'));
  });
}

beforeEach(() => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2026-11-25T10:00:00Z'));
});

afterEach(() => {
  vi.useRealTimers();
});

describe('useNow', () => {
  it('ticks every second while active', () => {
    const { result } = renderHook(() => useNow(true));
    const start = result.current;
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(result.current - start).toBe(3000);
  });

  it('waits while the page is hidden and reads the time afresh when it shows', () => {
    const { result } = renderHook(() => useNow(true));
    const start = result.current;
    setHidden(true);
    act(() => {
      vi.advanceTimersByTime(60_000);
    });
    expect(result.current).toBe(start);
    expect(vi.getTimerCount()).toBe(0);

    setHidden(false);
    expect(result.current - start).toBe(60_000);
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(result.current - start).toBe(61_000);
  });

  it('keeps ticking while the window is behind another app but still visible', () => {
    const { result } = renderHook(() => useNow(true));
    const start = result.current;
    setFocused(false);
    act(() => {
      vi.advanceTimersByTime(30_000);
    });
    expect(result.current - start).toBe(30_000);
    expect(vi.getTimerCount()).toBe(1);

    setFocused(true);
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(result.current - start).toBe(31_000);
  });

  it('does not tick while inactive', () => {
    renderHook(() => useNow(false));
    expect(vi.getTimerCount()).toBe(0);
  });
});
