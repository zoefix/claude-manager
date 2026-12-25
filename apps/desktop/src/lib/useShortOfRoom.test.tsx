import { act, render } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useShortOfRoom } from './useShortOfRoom';

/** What the line has, and what it needs for everything in it. */
const width = { has: 100, needs: 80 };
let resized = () => {};

beforeEach(() => {
  Object.assign(width, { has: 100, needs: 80 });
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const isWhole = (this as HTMLElement).style.width === 'max-content';
    return new DOMRect(0, 0, isWhole ? width.needs : width.has, 16);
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

function Line({ text = 'claude2', isWanted }: { text?: string; isWanted?: boolean }) {
  const line = useRef<HTMLParagraphElement>(null);
  useShortOfRoom(line, isWanted);
  return <p ref={line}>{text}</p>;
}

describe('a line that is short of room', () => {
  it('is marked while it has less than it needs, and no longer once it has it', () => {
    const { container } = render(<Line />);
    const line = container.querySelector('p');
    expect(line).not.toHaveAttribute('data-short');
    width.has = 79;
    act(() => resized());
    expect(line).toHaveAttribute('data-short');
    width.has = 80;
    act(() => resized());
    expect(line).not.toHaveAttribute('data-short');
  });

  it('is looked at again when it holds something else', () => {
    const { container, rerender } = render(<Line />);
    width.needs = 140;
    rerender(<Line text="firstname.lastname@example.com" />);
    expect(container.querySelector('p')).toHaveAttribute('data-short');
  });

  it('is not marked for what is lost in measuring, and keeps nothing of the measuring', () => {
    width.needs = 100.4;
    const { container } = render(<Line />);
    const line = container.querySelector('p');
    expect(line).not.toHaveAttribute('data-short');
    expect(line?.style).toHaveLength(0);
  });

  it('is left alone where nothing in it could give way', () => {
    width.needs = 140;
    const { container } = render(<Line isWanted={false} />);
    act(() => resized());
    expect(container.innerHTML).toBe('<p>claude2</p>');
  });
});
