// Test support: an `IntersectionObserver` whose elements come into view when the test says so.
// Only tests import this.
import { act } from '@testing-library/react';
import { vi } from 'vitest';

export class FakeIntersection {
  /** Those that still watch something. */
  static readonly all = new Set<FakeIntersection>();
  private readonly watched = new Set<Element>();

  constructor(
    private readonly report: (entries: { target: Element; isIntersecting: boolean }[]) => void,
    readonly options: IntersectionObserverInit = {},
  ) {}

  /** In place of the browser's own, until `vi.unstubAllGlobals()`. */
  static install(): void {
    FakeIntersection.all.clear();
    vi.stubGlobal('IntersectionObserver', FakeIntersection);
  }

  /** Whether anybody would hear of `target`: a component watches one only after it was drawn. */
  static isWatched(target: Element): boolean {
    return [...FakeIntersection.all].some((observer) => observer.watched.has(target));
  }

  static scroll(target: Element, isIntersecting: boolean): void {
    act(() => {
      for (const observer of FakeIntersection.all) {
        if (observer.watched.has(target)) observer.report([{ target, isIntersecting }]);
      }
    });
  }

  observe(element: Element): void {
    this.watched.add(element);
    FakeIntersection.all.add(this);
  }

  unobserve(element: Element): void {
    this.watched.delete(element);
  }

  disconnect(): void {
    this.watched.clear();
    FakeIntersection.all.delete(this);
  }
}
