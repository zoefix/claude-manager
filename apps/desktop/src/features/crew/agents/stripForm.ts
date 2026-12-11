// Which way the subagent strip says its counts: the sentence, short words, or an icon and a
// number for each kind. Chosen by measuring each against the room there is, so no count is ever
// cut short, in any language.
import { type RefObject, useLayoutEffect, useState } from 'react';

export type StripForm = 'full' | 'short' | 'pairs';

export const STRIP_FORMS: readonly StripForm[] = ['full', 'short', 'pairs'];

/** The strip reaches this far past its box on the left, to line its dots up with the title. */
const BLEED = 6;

/** The widest form that fits; the sentence where nothing was laid out to measure. */
export function chooseForm(room: number, widths: Readonly<Record<StripForm, number>>): StripForm {
  if (room <= 0 || widths.full <= 0) return 'full';
  // A pixel to spare, so rounding never clips the last number.
  if (widths.full <= room - 1) return 'full';
  if (widths.short <= room - 1) return 'short';
  return 'pairs';
}

/**
 * The form for the room `box` gives, from the forms laid out unseen in `layer` (each marked
 * `data-form`); measured again as the box resizes, the forms change, or fonts arrive.
 */
export function useStripForm(
  box: RefObject<HTMLElement | null>,
  layer: RefObject<HTMLElement | null>,
  said: string,
): StripForm {
  const [form, setForm] = useState<StripForm>('full');
  // biome-ignore lint/correctness/useExhaustiveDependencies: what is said changes the widths.
  useLayoutEffect(() => {
    const element = box.current;
    const forms = layer.current;
    if (!element || !forms) return;
    const decide = () => {
      const style = getComputedStyle(element);
      const padding =
        (Number.parseFloat(style.paddingLeft) || 0) + (Number.parseFloat(style.paddingRight) || 0);
      const room = element.clientWidth > 0 ? element.clientWidth - padding + BLEED : 0;
      const width = (each: StripForm) =>
        forms.querySelector<HTMLElement>(`[data-form="${each}"]`)?.getBoundingClientRect().width ??
        0;
      setForm(
        chooseForm(room, { full: width('full'), short: width('short'), pairs: width('pairs') }),
      );
    };
    decide();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(decide);
    observer.observe(element);
    observer.observe(forms);
    return () => observer.disconnect();
  }, [box, layer, said]);
  return form;
}
