import '@testing-library/jest-dom/vitest';
import '@/i18n/types';
import { cleanup, configure } from '@testing-library/react';
import { afterAll, afterEach } from 'vitest';

// A busy computer can take seconds to get there; a test that passes waits no longer for this.
configure({ asyncUtilTimeout: 10_000 });

afterEach(() => {
  cleanup();
  localStorage.clear();
  delete window.__cmWindowShown;
});

// A page takes its timers with it when it goes. Here they are Node's and would go on, so those a
// file's tests leave waiting are stopped after the last one, before its page is gone.
const waiting = new Set<ReturnType<typeof setTimeout>>();
const { setTimeout: start, clearTimeout: stop } = globalThis;
globalThis.setTimeout = ((run: (...all: unknown[]) => void, after?: number, ...all: unknown[]) => {
  const timer = start(() => {
    waiting.delete(timer);
    run(...all);
  }, after);
  waiting.add(timer);
  return timer;
}) as typeof setTimeout;
afterAll(() => {
  for (const timer of waiting) stop(timer);
});

// jsdom lacks these browser APIs; the app only needs them to exist.
if (!window.matchMedia) {
  window.matchMedia = (query: string) =>
    ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    }) as MediaQueryList;
}

if (!('ResizeObserver' in window)) {
  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  Object.assign(window, { ResizeObserver: ResizeObserverStub });
}

Element.prototype.scrollIntoView ??= () => {};
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
Element.prototype.hasPointerCapture ??= () => false;
// Nothing animates here; react-aria's gliding selections ask what is running before they move.
Element.prototype.getAnimations ??= () => [];
window.scrollTo = () => {};
HTMLCanvasElement.prototype.getContext = (() =>
  null) as typeof HTMLCanvasElement.prototype.getContext;
