import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SUSPENSION_RENEWAL_MS, useHotkeySuspension } from './useHotkeySuspension';

let suspensions: boolean[];

beforeEach(() => {
  vi.useFakeTimers();
  suspensions = [];
  mockIPC((command, payload) => {
    if (command === 'voice_suspend_hotkey') {
      suspensions.push((payload as { suspended: boolean }).suspended);
    }
    return null;
  });
});

afterEach(() => {
  vi.useRealTimers();
  clearMocks();
  delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

describe('suspending the global hotkey', () => {
  it('renews the suspension well before the shell gives up on it, then resumes', async () => {
    const { rerender, unmount } = renderHook(
      ({ isSuspended }) => useHotkeySuspension(isSuspended),
      { initialProps: { isSuspended: false } },
    );
    await vi.advanceTimersByTimeAsync(SUSPENSION_RENEWAL_MS * 2);
    expect(suspensions).toEqual([]);

    rerender({ isSuspended: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(suspensions).toEqual([true]);
    await vi.advanceTimersByTimeAsync(SUSPENSION_RENEWAL_MS);
    await vi.advanceTimersByTimeAsync(SUSPENSION_RENEWAL_MS);
    expect(suspensions).toEqual([true, true, true]);
    expect(SUSPENSION_RENEWAL_MS).toBeLessThan(30_000);

    rerender({ isSuspended: false });
    await vi.advanceTimersByTimeAsync(SUSPENSION_RENEWAL_MS * 3);
    expect(suspensions).toEqual([true, true, true, false]);

    rerender({ isSuspended: true });
    unmount();
    await vi.advanceTimersByTimeAsync(SUSPENSION_RENEWAL_MS * 3);
    expect(suspensions).toEqual([true, true, true, false, true, false]);
  });

  it('asks nothing of the browser preview, which has no shell', async () => {
    clearMocks();
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    const { unmount } = renderHook(() => useHotkeySuspension(true));
    await vi.advanceTimersByTimeAsync(SUSPENSION_RENEWAL_MS);
    unmount();
    expect(suspensions).toEqual([]);
  });
});
