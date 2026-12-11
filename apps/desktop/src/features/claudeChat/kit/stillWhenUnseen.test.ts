import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { STILL, stillWhenUnseen } from './stillWhenUnseen';

type Callback = (entries: Partial<IntersectionObserverEntry>[]) => void;

let report: Callback = () => {};
const observed = new Set<Element>();

class FakeObserver {
  constructor(callback: Callback) {
    report = callback;
  }
  observe(element: Element) {
    observed.add(element);
  }
  unobserve(element: Element) {
    observed.delete(element);
  }
  disconnect() {}
}

function setHidden(isHidden: boolean) {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(isHidden ? 'hidden' : 'visible');
  document.dispatchEvent(new Event('visibilitychange'));
}

function setFocused(isFocused: boolean) {
  vi.spyOn(document, 'hasFocus').mockReturnValue(isFocused);
  window.dispatchEvent(new FocusEvent(isFocused ? 'focus' : 'blur'));
}

const seen = (target: Element, isIntersecting: boolean) => report([{ target, isIntersecting }]);

beforeEach(() => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  vi.stubGlobal('IntersectionObserver', FakeObserver);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('stillWhenUnseen', () => {
  it('keeps an element still while it is scrolled out of sight', () => {
    const element = document.createElement('span');
    const release = stillWhenUnseen(element);
    expect(observed.has(element)).toBe(true);
    expect(element.hasAttribute(STILL)).toBe(false);

    seen(element, false);
    expect(element.hasAttribute(STILL)).toBe(true);
    seen(element, true);
    expect(element.hasAttribute(STILL)).toBe(false);
    release?.();
  });

  it('keeps every element still while the page is hidden, and lets them go when it shows', () => {
    const first = document.createElement('span');
    const second = document.createElement('span');
    const releases = [stillWhenUnseen(first), stillWhenUnseen(second)];
    seen(second, false);

    setHidden(true);
    expect([first.hasAttribute(STILL), second.hasAttribute(STILL)]).toEqual([true, true]);
    setHidden(false);
    // Out of sight it stays still all the same.
    expect([first.hasAttribute(STILL), second.hasAttribute(STILL)]).toEqual([false, true]);
    for (const release of releases) release?.();
  });

  it('keeps elements moving while the window is only behind another app', () => {
    const first = document.createElement('span');
    const second = document.createElement('span');
    const releases = [stillWhenUnseen(first), stillWhenUnseen(second)];
    seen(second, false);

    setFocused(false);
    // Scrolled away it is still, behind another app it is not.
    expect([first.hasAttribute(STILL), second.hasAttribute(STILL)]).toEqual([false, true]);
    setFocused(true);
    expect([first.hasAttribute(STILL), second.hasAttribute(STILL)]).toEqual([false, true]);
    for (const release of releases) release?.();
  });

  it('starts moving in a window that is already behind another app', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const element = document.createElement('span');
    const release = stillWhenUnseen(element);
    expect(element.hasAttribute(STILL)).toBe(false);
    release?.();
  });

  it('lets an element go when it is no longer watched', () => {
    const element = document.createElement('span');
    const release = stillWhenUnseen(element);
    seen(element, false);
    release?.();
    expect(element.hasAttribute(STILL)).toBe(false);
    expect(observed.has(element)).toBe(false);
    setHidden(true);
    setFocused(false);
    expect(element.hasAttribute(STILL)).toBe(false);
  });
});
