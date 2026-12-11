import { describe, expect, it } from 'vitest';
import { planInsert, typeIntoField } from './insertText';

function at(value: string, caret: number, text: string) {
  const plan = planInsert(value, caret, caret, text);
  return plan && { value: plan.value, caret: plan.caret };
}

describe('planInsert', () => {
  it('goes into an empty box as it is, trimmed', () => {
    expect(at('', 0, '  fix the build \n')).toEqual({ value: 'fix the build', caret: 13 });
  });

  it('adds a space only between words that would run together', () => {
    expect(at('please', 6, 'fix it')).toEqual({ value: 'please fix it', caret: 13 });
    expect(at('please ', 7, 'fix it')).toEqual({ value: 'please fix it', caret: 13 });
    expect(at('then run', 0, 'first build')).toEqual({
      value: 'first build then run',
      caret: 11,
    });
    expect(at('see ()', 5, 'this')).toEqual({ value: 'see (this)', caret: 9 });
  });

  it('adds no space next to Chinese or Japanese', () => {
    expect(at('請幫我', 3, '修正這個錯誤')).toEqual({ value: '請幫我修正這個錯誤', caret: 9 });
    expect(at('run', 3, '測試')).toEqual({ value: 'run測試', caret: 5 });
    expect(at('好。', 2, 'Next')).toEqual({ value: '好。Next', caret: 6 });
  });

  it('adds no space before closing punctuation', () => {
    expect(at('done', 4, ', thanks')).toEqual({ value: 'done, thanks', caret: 12 });
  });

  it('puts text of several lines on lines of its own', () => {
    expect(at('Context: x', 10, 'Goal\n- a')).toEqual({
      value: 'Context: x\nGoal\n- a',
      caret: 19,
    });
    expect(at('ab', 1, 'one\ntwo')).toEqual({ value: 'a\none\ntwo\nb', caret: 9 });
    expect(at('top\n', 4, 'one\r\ntwo')).toEqual({ value: 'top\none\ntwo', caret: 11 });
  });

  it('replaces what is selected', () => {
    const plan = planInsert('fix the bug now', 4, 11, 'the crash');
    expect(plan?.value).toBe('fix the crash now');
    expect(plan?.caret).toBe(13);
  });

  it('keeps offsets inside the text and has nothing to put in for blank text', () => {
    expect(at('abc', 99, 'd')?.value).toBe('abc d');
    expect(at('abc', -3, 'd')?.value).toBe('d abc');
    expect(planInsert('abc', 1, 1, ' \n ')).toBeNull();
  });
});

describe('typeIntoField', () => {
  it('leaves a read-only field alone, for the caller to decide', () => {
    const field = document.createElement('textarea');
    field.readOnly = true;
    document.body.append(field);
    const plan = planInsert('', 0, 0, 'hi');
    expect(plan && typeIntoField(field, plan)).toBe(false);
    expect(field.value).toBe('');
    field.remove();
  });

  it('says so when the editing commands did not type it', () => {
    const field = document.createElement('textarea');
    document.body.append(field);
    const plan = planInsert('', 0, 0, 'hi');
    // jsdom has no editing commands: the caller sets the value itself.
    expect(plan && typeIntoField(field, plan)).toBe(false);
    field.remove();
  });
});
