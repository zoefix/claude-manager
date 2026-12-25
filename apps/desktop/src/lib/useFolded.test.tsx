import { act, render, waitFor } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useFolded } from './useFolded';

const PARTS = ['build', 'mode', 'agent'];
/** What the row needs with its marks alone, and what the words of each part add. */
const MARKS = 100;
const WORDS: Record<string, number> = { build: 90, mode: 40, agent: 30 };
const row = { has: 300, name: 0 };
let resized = () => {};

const element = () => document.querySelector('p') as HTMLElement;

beforeEach(() => {
  Object.assign(row, { has: 300, name: 0 });
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const { style, dataset } = this as HTMLElement;
    if (style.width !== 'max-content') return new DOMRect(0, 0, row.has, 16);
    const folded = dataset.folded?.split(' ') ?? [];
    const words = PARTS.filter((part) => !folded.includes(part));
    const needs = words.reduce((sum, part) => sum + (WORDS[part] ?? 0), MARKS + row.name);
    return new DOMRect(0, 0, needs, 16);
  });
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(told: () => void) {
        resized = told;
      }
      observe() {}
      disconnect() {
        resized = () => {};
      }
    },
  );
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function Row({ text = 'app' }: { text?: string }) {
  const own = useRef<HTMLParagraphElement>(null);
  const folded = useFolded(own, PARTS);
  return (
    <p ref={own} data-folded={folded || undefined}>
      <span>{text}</span>
      <output>{folded}</output>
    </p>
  );
}

/** What has stepped back in a row of `width`, by the element and by what the component is told. */
function at(width: number): [string | undefined, string | undefined] {
  row.has = width;
  act(() => resized());
  return [element().dataset.folded, element().querySelector('output')?.textContent];
}

describe('a row short of room', () => {
  it('folds one part after another, in the order given, and only as many as it takes', () => {
    render(<Row />);
    expect([300, 260, 259, 170, 169, 130, 129, 40].map(at)).toEqual([
      [undefined, ''],
      [undefined, ''],
      ['build', 'build'],
      ['build', 'build'],
      ['build mode', 'build mode'],
      ['build mode', 'build mode'],
      ['build mode agent', 'build mode agent'],
      // Nothing is left to fold: what gives way then is up to the styles.
      ['build mode agent', 'build mode agent'],
    ]);
  });

  it('has its words back as soon as there is room again', () => {
    render(<Row />);
    expect([100, 130, 170, 260].map((width) => at(width)[0])).toEqual([
      'build mode agent',
      'build mode',
      'build',
      undefined,
    ]);
  });

  it('is right from the first picture on', () => {
    row.has = 170;
    render(<Row />);
    expect(element()).toHaveAttribute('data-folded', 'build');
  });

  it('is looked at again when it says something else, whoever changed it', async () => {
    const { rerender } = render(<Row />);
    row.name = 60;
    rerender(<Row text="a-much-longer-name" />);
    await waitFor(() => expect(element()).toHaveAttribute('data-folded', 'build'));
    row.name = 0;
    rerender(<Row />);
    await waitFor(() => expect(element()).not.toHaveAttribute('data-folded'));
  });

  it('folds for a fraction of a pixel too, which would cut a name short', () => {
    render(<Row />);
    expect(at(260)[0]).toBeUndefined();
    expect(at(259.9)[0]).toBe('build');
  });

  it('keeps nothing of the measuring', () => {
    render(<Row />);
    expect(at(170)[0]).toBe('build');
    expect(element().style).toHaveLength(0);
    expect(element()).not.toHaveAttribute('data-measured');
  });

  it('is measured with what it says a name can do with', () => {
    const seen = vi.fn();
    vi.mocked(Element.prototype.getBoundingClientRect).mockImplementation(function (this: Element) {
      seen((this as HTMLElement).style.width, this.hasAttribute('data-measured'));
      return new DOMRect(0, 0, 10, 16);
    });
    render(<Row />);
    expect(seen.mock.calls).toEqual([
      ['', false],
      ['max-content', true],
    ]);
  });
});
