import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeIntersection } from './intersectionTestKit';
import { watchNear } from './nearView';

let view: HTMLElement;
let element: HTMLElement;

beforeEach(() => {
  view = document.createElement('div');
  view.style.overflowY = 'auto';
  const row = view.appendChild(document.createElement('div'));
  element = row.appendChild(document.createElement('span'));
  document.body.append(view);
});

afterEach(() => {
  view.remove();
  vi.unstubAllGlobals();
});

describe('what is about to be seen', () => {
  it('is told each time it comes near the edge of what scrolls, or goes', () => {
    FakeIntersection.install();
    const told = vi.fn();
    const stop = watchNear(element, told);
    const [observer] = FakeIntersection.all;
    expect(observer?.options).toMatchObject({ root: view, rootMargin: '600px 0px' });
    expect(told).not.toHaveBeenCalled();

    FakeIntersection.scroll(element, true);
    FakeIntersection.scroll(element, false);
    expect(told.mock.calls).toEqual([[true], [false]]);

    stop();
    FakeIntersection.scroll(element, true);
    expect(told).toHaveBeenCalledTimes(2);
  });

  it('is near at once where nothing can tell', () => {
    vi.stubGlobal('IntersectionObserver', undefined);
    const told = vi.fn();
    watchNear(element, told)();
    expect(told.mock.calls).toEqual([[true]]);
  });
});
