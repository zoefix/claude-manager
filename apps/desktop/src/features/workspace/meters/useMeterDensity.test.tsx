import { act, render } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type MeterDensity, useMeterDensity } from './useMeterDensity';

/** How wide the header is, and what stands in it. */
const NAME = 60;
const COMMANDS = 100;
const METERS: Record<MeterDensity, number> = {
  full: 300,
  icons: 240,
  figures: 180,
  core: 90,
  none: 0,
};
let header = 1000;
let resized = () => {};

const capsule = () => document.querySelector<HTMLElement>('[data-meter-capsule]');
const titles = () => document.querySelector<HTMLElement>('[data-header-titles]');

/** What the meters leave to the name and the commands. */
function left(): number {
  const density = (capsule()?.dataset.density as MeterDensity | undefined) ?? 'none';
  return Math.max(0, header - METERS[density]);
}
function needed(): number {
  return NAME + (titles()?.hasAttribute('data-short') ? 0 : COMMANDS);
}

beforeEach(() => {
  header = 1000;
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    if (this === titles()) {
      const isWhole = (this as HTMLElement).style.width === 'max-content';
      return new DOMRect(0, 0, isWhole ? needed() : Math.min(needed(), left()), 16);
    }
    return new DOMRect(0, 0, left(), 16);
  });
  vi.spyOn(Element.prototype, 'scrollWidth', 'get').mockImplementation(() =>
    Math.min(needed(), left()),
  );
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(told: () => void) {
        resized = told;
      }
      observe() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function Header({ isShown }: { isShown: boolean }) {
  const root = useRef<HTMLElement>(null);
  const density = useMeterDensity(root, isShown);
  return (
    <header ref={root}>
      <div data-header-identity>
        <div data-header-titles />
      </div>
      <div data-header-trailing>{isShown && <div data-meter-capsule data-density={density} />}</div>
    </header>
  );
}

/** The meters shown at a width, and whether the commands stand beside the name. */
function at(width: number): [string | undefined, boolean] {
  header = width;
  act(() => resized());
  return [capsule()?.dataset.density, !titles()?.hasAttribute('data-short')];
}

describe('what gives way in the header', () => {
  it('is the meters first, and what stands beside the name only once they are gone', () => {
    render(<Header isShown />);
    const widths = [1000, 420, 360, 270, 180, 160, 159, 60];
    const shown = widths.map(at);
    expect(shown).toEqual([
      ['full', true],
      ['icons', true],
      ['figures', true],
      ['core', true],
      ['none', true],
      ['none', true],
      ['none', false],
      ['none', false],
    ]);
    // The same on the way back: nothing hangs on what was shown before.
    expect([...widths].reverse().map(at)).toEqual(shown.reverse());
  });

  it('is what stands beside the name where there are no meters', () => {
    render(<Header isShown={false} />);
    expect(at(160)).toEqual([undefined, true]);
    expect(at(159)).toEqual([undefined, false]);
  });
});
