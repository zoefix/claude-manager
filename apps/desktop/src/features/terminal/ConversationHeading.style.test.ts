import { describe, expect, it } from 'vitest';
import panes from '@/features/claudeChat/ChatPaneSwitch.module.css?raw';
import tag from '@/features/claudeChat/ProviderTag.module.css?raw';
import tasks from '@/features/claudeChat/tasks/TasksButton.module.css?raw';
import beside from './BesideSwitch.module.css?raw';
import cli from './CliSessionsButton.module.css?raw';
import css from './ConversationHeading.module.css?raw';
import area from './TerminalArea.module.css?raw';

/** The declarations of the first rule written for exactly `selector` in `source`. */
function rule(source: string, selector: string): string {
  const start = source.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('}', start));
}

/** The pixels a declaration of `property` gives in `declarations`. */
function pixels(declarations: string, property: string): number {
  const value = new RegExp(`(?:^|[\\s;{])${property}:\\s*(\\d+)px;`).exec(declarations);
  expect(value, property).not.toBeNull();
  return Number(value?.[1]);
}

describe('the conversation’s heading in the card’s bar', () => {
  it('keeps to one line: what does not fit beside the title wraps onto a line that is clipped', () => {
    const heading = rule(css, '.heading');
    for (const part of [
      'flex-wrap: wrap',
      'align-content: flex-start',
      'height: 1lh',
      'overflow: clip',
      'min-width: 0',
    ]) {
      expect(heading).toContain(part);
    }
  });

  it('never leaves the place as a lone icon: it asks for its icon and a few characters, never less', () => {
    const place = rule(css, '.place');
    // Shrinking nothing, it joins the title's line only with that much room, else it wraps whole.
    expect(place).toContain('flex: 1 0 calc(var(--place-icon) + var(--place-gap) + 5em)');
    expect(place).toContain('gap: var(--place-gap)');
    expect(place).toContain('max-width: max-content');
    expect(place).toContain('font-size: 12px');
    const icon = rule(css, '.place svg:global(.lucide)');
    expect(icon).toContain('flex: none');
    expect(icon).toContain('width: var(--place-icon)');
    expect(icon).toContain('height: var(--place-icon)');
  });

  it('lets the title and the place’s name end in an ellipsis', () => {
    for (const selector of ['.title', '.placeName']) {
      const text = rule(css, selector);
      for (const part of ['min-width: 0', 'overflow: hidden', 'text-overflow: ellipsis']) {
        expect(text, selector).toContain(part);
      }
      expect(text, selector).toContain('white-space: nowrap');
    }
  });

  it('cuts a long title short before the name of the agent it is with', () => {
    const named = rule(css, '.named');
    for (const part of ['display: inline-flex', 'min-width: 0']) expect(named).toContain(part);
    expect(tag).toContain('flex: none');
  });

  it('asks for no more than six characters of its title before the names beside it give way', () => {
    expect(rule(css, '[data-measured] .title')).toContain('max-width: 7em');
    expect(rule(css, '[data-measured] .place')).toContain('position: absolute');
    expect(rule(tag, '[data-folded~="agent"] .tag')).toContain('overflow: hidden');
    for (const labels of [panes, beside]) {
      expect(rule(labels, '[data-folded~="panes"] .label')).toContain('display: none');
    }
  });

  it('is not hidden by the card’s width, which counts the conversation list beside the bar', () => {
    expect(css).not.toContain('@container');
    expect(css).not.toContain('display: none');
  });
});

describe('the bar’s tools', () => {
  it('stand apart from the heading by twice the spacing between them', () => {
    const bar = rule(area, '.bar');
    const trailing = rule(area, '.trailing');
    expect(trailing).toContain('flex: none');
    const between = pixels(trailing, 'gap');
    expect(pixels(bar, 'gap') + pixels(trailing, 'margin-inline-start')).toBe(2 * between);
  });

  it('show running tasks in a capsule like the bar’s other counts', () => {
    const running = rule(tasks, '.button[data-running]');
    const count = rule(cli, '.button');
    for (const part of ['height: var(--control-small)', 'border-radius: var(--radius-control)']) {
      expect(running).toContain(part);
      expect(count).toContain(part);
    }
  });
});
