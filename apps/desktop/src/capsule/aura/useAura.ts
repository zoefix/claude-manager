import {
  createContext,
  type RefObject,
  useContext,
  useEffect,
  useLayoutEffect,
  useState,
} from 'react';
import { onCapsuleShown } from '../capsuleShell';
import { AuraEngine } from './engine';
import type { AuraLayout } from './motion';

/** The running aura, for the parts of the page that report their layout to it. */
export const AuraContext = createContext<AuraEngine | null>(null);

/** Starts the aura on `canvas` behind `stage`; `isFlat` while there is no WebGL to draw it. */
export function useAuraEngine(
  stage: RefObject<HTMLElement | null>,
  canvas: RefObject<HTMLCanvasElement | null>,
): { engine: AuraEngine | null; isFlat: boolean } {
  const [engine, setEngine] = useState<AuraEngine | null>(null);
  const [isFlat, setIsFlat] = useState(true);
  useEffect(() => {
    if (!stage.current || !canvas.current) return;
    const started = new AuraEngine(stage.current, canvas.current, setIsFlat);
    const stopListening = onCapsuleShown((isShown) => started.setShown(isShown));
    setEngine(started);
    return () => {
      stopListening();
      started.dispose();
      setEngine(null);
    };
  }, [stage, canvas]);
  return { engine, isFlat };
}

/** The elements a capsule surface lays its body, orb and voice out with. */
export interface SurfaceParts {
  section: RefObject<HTMLElement | null>;
  orb: RefObject<HTMLElement | null>;
  wave: RefObject<HTMLElement | null>;
}

/** Tells the aura where the surface laid itself out, after every render. */
export function useAuraLayout(parts: SurfaceParts, session: string | null, isActive: boolean) {
  const engine = useContext(AuraContext);
  useLayoutEffect(() => {
    const section = parts.section.current;
    if (!engine || !isActive || !section) return;
    engine.setLayout(measure(engine.stage, section, parts, session));
  });
}

function measure(
  stage: HTMLElement,
  section: HTMLElement,
  parts: SurfaceParts,
  session: string | null,
): AuraLayout {
  const at = within(stage, section);
  const radius = Number.parseFloat(getComputedStyle(section).borderTopLeftRadius) || 0;
  const orb = parts.orb.current;
  const wave = parts.wave.current;
  const orbAt = orb ? within(stage, orb) : null;
  const waveAt = wave ? within(stage, wave) : null;
  return {
    session,
    box: {
      x: at.x,
      y: at.y,
      width: section.offsetWidth,
      height: section.offsetHeight,
      radius,
    },
    orb:
      orb && orbAt
        ? {
            x: orbAt.x + orb.offsetWidth / 2,
            y: orbAt.y + orb.offsetHeight / 2,
            radius: orb.offsetWidth / 2,
          }
        : null,
    wave:
      wave && waveAt
        ? { start: waveAt.x, end: waveAt.x + wave.offsetWidth, height: wave.offsetHeight }
        : null,
  };
}

/** Layout position from the stage's top left, untouched by any transform still animating. */
function within(stage: HTMLElement, element: HTMLElement): { x: number; y: number } {
  let x = 0;
  let y = 0;
  let node: HTMLElement | null = element;
  while (node && node !== stage) {
    x += node.offsetLeft;
    y += node.offsetTop;
    node = node.offsetParent instanceof HTMLElement ? node.offsetParent : null;
  }
  return { x, y };
}
