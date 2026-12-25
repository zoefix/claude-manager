import { describe, expect, it } from 'vitest';
import conversation from '../crew/chat/Conversation.module.css?raw';
import asks from '../crew/chat/LeadAsks.module.css?raw';
import taskBox from '../crew/task/TaskComposer.module.css?raw';
import task from '../crew/task/TaskView.module.css?raw';
import css from './Composer.module.css?raw';

/** The declarations of the rule in `source` written for exactly `selector`. */
function rule(source: string, selector: string): string {
  const start = source.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('}', start));
}

describe('a box with too little height for its text', () => {
  it('gives way down to some three lines, with the photos and the controls whole', () => {
    const least = '--composer-least: calc(3 * var(--leading-callout) + var(--composer-line)';
    expect(rule(css, '.frame:has(.input[data-tall])')).toContain(`${least} + 24px);`);
    expect(rule(css, '.frame:has(.input[data-tall] > .images)')).toContain(`${least} + 92px);`);
    // A height beside `flex-basis: content` is only how far it may shrink.
    expect(rule(css, '.box')).toContain('flex: 0 1 content;');
    expect(rule(css, '.box:has(.input[data-tall])')).toContain('height: var(--composer-least);');
  });

  it('takes it from the text alone, which scrolls', () => {
    for (const selector of ['.anchor', '.input[data-tall]']) {
      expect(rule(css, selector), selector).toContain('min-height: 0;');
    }
    expect(rule(css, '.input[data-tall]')).toContain('display: grid;');
    expect(rule(css, '.input[data-tall] > .slot')).toContain('min-height: var(--composer-line);');
    expect(rule(css, '.input[data-tall] > .slot')).toContain('flex-direction: column;');
    expect(rule(css, '.field')).toContain('overflow-y: auto;');
    expect(rule(taskBox, '.hint')).toContain('flex: none;');
  });

  it('is the last to give way over a task, and over 駕駛員 but for its questions', () => {
    const box = ':has([data-field-row])';
    expect(rule(conversation, '.composerSlot')).toContain('max-height: 100%;');
    expect(rule(conversation, `.composerSlot > :not(${box})`)).toContain('flex-shrink: 1e12;');
    // Only down to its least height: the questions, which scroll, give the rest. With nothing under
    // it, some of the room there goes first.
    const own = rule(conversation, `.composerSlot > ${box}`);
    expect(own).toContain('flex: 0 1e6 content;');
    expect(own).toContain('height: var(--composer-least, auto);');
    const last = rule(conversation, `.composerSlot > ${box}:last-child`);
    expect(last).toContain('height: calc(var(--composer-least) - 8px);');
    expect(rule(conversation, '.composerSlot > .asks')).toContain('flex-shrink: 1;');
    expect(rule(asks, '.fold')).toContain('overflow-y: auto;');
    expect(rule(task, `.foot > ${box}`)).toContain('min-height: 0;');
    expect(rule(task, '.cards')).toContain('flex: 0 1000000 auto;');
  });
});
