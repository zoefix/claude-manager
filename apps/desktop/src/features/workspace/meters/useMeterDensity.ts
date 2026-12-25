import { type RefObject, useLayoutEffect, useState } from 'react';
import { markShortOfRoom } from '@/lib/useShortOfRoom';

/**
 * How much of the meters the header has room for, most first: words and lines, icons and lines,
 * icons and figures, only processors and memory, nothing.
 */
export const METER_DENSITIES = ['full', 'icons', 'figures', 'core', 'none'] as const;
export type MeterDensity = (typeof METER_DENSITIES)[number];

/** Room the account's name keeps beyond what it needs, so a proxy's latency can grow a little. */
const SLACK = 16;

/**
 * Picks the richest density that leaves the account's name and badges whole. Each try sets the
 * capsule's `data-density` and measures, so the header settles in one frame; it tries again
 * whenever the header or anything else in it changes size. Only once the meters are gone is
 * anything beside the name to give way: the titles are marked `data-short` then.
 */
export function useMeterDensity(
  header: RefObject<HTMLElement | null>,
  isShown: boolean,
): MeterDensity {
  const [density, setDensity] = useState<MeterDensity>('full');

  useLayoutEffect(() => {
    const root = header.current;
    if (!root) return;
    const settle = () => {
      const capsule = root.querySelector<HTMLElement>('[data-meter-capsule]');
      const identity = root.querySelector<HTMLElement>('[data-header-identity]');
      const titles = root.querySelector<HTMLElement>('[data-header-titles]');
      if (!identity || !titles) return;
      titles.removeAttribute('data-short');
      if (isShown && capsule) {
        const richest = richestIn(capsule, identity, titles);
        setDensity(richest);
        if (richest !== 'none') return;
      }
      markShortOfRoom(titles);
    };
    settle();
    const observer = new ResizeObserver(settle);
    observer.observe(root);
    // The name, and the proxy and actions beside the meters, change size on their own.
    const titles = root.querySelector('[data-header-titles]');
    if (titles) observer.observe(titles);
    for (const element of root.querySelector('[data-header-trailing]')?.children ?? []) {
      if (!element.hasAttribute('data-meter-capsule')) observer.observe(element);
    }
    return () => observer.disconnect();
  }, [header, isShown]);

  return density;
}

function richestIn(capsule: HTMLElement, identity: HTMLElement, titles: HTMLElement): MeterDensity {
  const room = () =>
    identity.getBoundingClientRect().right -
    (titles.getBoundingClientRect().left + titles.scrollWidth);
  const fits = (candidate: MeterDensity) => {
    capsule.dataset.density = candidate;
    return candidate === 'none' || room() >= SLACK;
  };
  return METER_DENSITIES.find(fits) ?? 'none';
}
