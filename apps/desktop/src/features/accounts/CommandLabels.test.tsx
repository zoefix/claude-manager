import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { codexAlone, codexBeside, sampleInstance } from '@/test/fixtures';
import { CommandLabels } from './CommandLabels';

const personal = sampleInstance('personal');

const labelsOf = (view: typeof personal) => {
  const { container } = render(<CommandLabels view={view} />);
  return [...container.querySelectorAll('span')]
    .filter((label) => label.childElementCount === 0)
    .map((label) => label.textContent);
};

describe('the commands beside an account’s name', () => {
  it.each([
    ['one with Claude alone', personal, ['claude2']],
    ['one with Codex alone', codexAlone(personal), ['codex2']],
    ['one with both', codexBeside(personal), ['claude2', 'codex2']],
  ])('are those of all its agents, for %s', (_, view, commands) => {
    expect(labelsOf(view)).toEqual(commands);
  });

  it('stand by themselves where there is only one, as they always did', () => {
    const { container } = render(<CommandLabels view={personal} />);
    expect(container.children).toHaveLength(1);
    expect(container.firstElementChild).toHaveTextContent('claude2');
    expect(container.firstElementChild?.childElementCount).toBe(0);
  });
});
