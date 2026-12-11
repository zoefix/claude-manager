import { describe, expect, it } from 'vitest';
import { parseColour } from './engine';
import { type AuraLayout, AuraMotion, voiceEnergy } from './motion';
import { Spring } from './spring';

const PILL: AuraLayout = {
  session: 's1',
  box: { x: 100, y: 216, width: 320, height: 48, radius: 24 },
  orb: { x: 124, y: 240, radius: 14 },
  wave: { start: 162, end: 310, height: 28 },
};

const CARD: AuraLayout = {
  session: 's1',
  box: { x: 64, y: 56, width: 400, height: 208, radius: 22 },
  orb: { x: 90, y: 82, radius: 14 },
  wave: null,
};

function run(motion: AuraMotion, seconds: number) {
  for (let elapsed = 0; elapsed < seconds; elapsed += 1 / 120) motion.step(1 / 120, false);
}

describe('the voice', () => {
  it('leaves room noise dark and lets speech light the aura', () => {
    expect(voiceEnergy(0)).toBe(0);
    expect(voiceEnergy(0.12)).toBe(0);
    expect(voiceEnergy(0.6)).toBeGreaterThan(0.6);
    expect(voiceEnergy(1)).toBe(1);
    expect(voiceEnergy(Number.NaN)).toBe(0);
  });
});

describe('the aura’s motion', () => {
  it('is born as the orb, then stretches into the capsule', () => {
    const motion = new AuraMotion();
    motion.setLayout(PILL);
    motion.setInput({ session: 's1', phase: 'recording', level: 0 });
    const born = motion.frame();
    expect(born.box.width).toBe(48);
    expect(born.box.height).toBe(48);
    expect(born.box.x + born.box.width / 2).toBe(124);
    expect(born.presence).toBe(0);
    expect(born.orb.radius).toBe(0);
    run(motion, 2);
    const grown = motion.frame();
    expect(grown.box.width).toBeCloseTo(320, 0);
    expect(grown.box.x).toBeCloseTo(100, 0);
    expect(grown.presence).toBeCloseTo(1, 2);
    expect(grown.orb.radius).toBeCloseTo(14, 1);
    expect(grown.listen).toBeCloseTo(1, 3);
  });

  it('waits for the layout of its own session before it is born', () => {
    const motion = new AuraMotion();
    motion.setLayout(PILL);
    motion.setInput({ session: 's2', phase: 'recording', level: 0 });
    expect(motion.frame().box.width).toBe(0);
    motion.setLayout({ ...PILL, session: 's2' });
    expect(motion.frame().box.width).toBe(48);
  });

  it('swells with the voice on a spring, without jumping', () => {
    const motion = new AuraMotion();
    motion.setLayout(PILL);
    motion.setInput({ session: 's1', phase: 'recording', level: 0 });
    run(motion, 1);
    motion.setInput({ session: 's1', phase: 'recording', level: 0.9 });
    motion.step(1 / 120, false);
    const first = motion.frame().energy;
    expect(first).toBeGreaterThan(0);
    expect(first).toBeLessThan(0.1);
    run(motion, 0.6);
    expect(motion.frame().energy).toBeGreaterThan(0.9);
    expect(motion.frame().wave.amplitude).toBeGreaterThan(10);
  });

  it('morphs the pill into the card, red-shifted, and lets the card come to rest', () => {
    const motion = new AuraMotion();
    motion.setLayout(PILL);
    motion.setInput({ session: 's1', phase: 'polishing', level: 0 });
    run(motion, 1);
    motion.setInput({ session: 's1', phase: 'failed', level: 0 });
    motion.setLayout(CARD);
    // The same session: no rebirth, the body travels.
    expect(motion.frame().box.width).toBeCloseTo(320, 0);
    run(motion, 1.5);
    const card = motion.frame();
    expect(card.box.height).toBeCloseTo(208, 0);
    expect(card.orb.y).toBeCloseTo(82, 0);
    expect(card.error).toBeCloseTo(1, 2);
    expect(card.polish).toBeCloseTo(0, 2);
    expect(motion.isAtRest()).toBe(false);
    run(motion, 6);
    expect(motion.isAtRest()).toBe(true);
  });

  it('settles with a flash once pasted', () => {
    const motion = new AuraMotion();
    motion.setLayout(PILL);
    motion.setInput({ session: 's1', phase: 'polishing', level: 0 });
    run(motion, 1);
    motion.setInput({ session: 's1', phase: 'done', level: 0 });
    expect(motion.frame().flash).toBe(1);
    run(motion, 1);
    expect(motion.frame().flash).toBeLessThan(0.05);
  });

  it('puts everything in place at once under reduced motion', () => {
    const motion = new AuraMotion();
    motion.setLayout(PILL);
    motion.setInput({ session: 's1', phase: 'recording', level: 0.9 });
    const before = motion.frame().time;
    motion.step(0, true);
    const still = motion.frame();
    expect(still.box.width).toBe(320);
    expect(still.presence).toBe(1);
    expect(still.energy).toBe(voiceEnergy(0.9));
    expect(still.flash).toBe(0);
    expect(still.time).toBe(before);
  });

  it('rests while idle', () => {
    const motion = new AuraMotion();
    expect(motion.isAtRest()).toBe(true);
    motion.setInput({ session: 's1', phase: 'recording', level: 0 });
    expect(motion.isAtRest()).toBe(false);
  });
});

describe('a spring', () => {
  it('reaches its target, overshooting a little when underdamped', () => {
    const spring = new Spring(0, 300, 14);
    spring.target = 1;
    let peak = 0;
    for (let step = 0; step < 240; step += 1) {
      spring.step(1 / 120);
      peak = Math.max(peak, spring.value);
    }
    expect(peak).toBeGreaterThan(1.05);
    expect(spring.value).toBeCloseTo(1, 3);
    expect(spring.isResting()).toBe(true);
  });

  it('survives a long stall without blowing up', () => {
    const spring = new Spring(0, 2000, 20);
    spring.target = 1;
    spring.step(5);
    expect(Math.abs(spring.value)).toBeLessThan(2);
  });
});

describe('the glass colour', () => {
  it('reads what the engine resolves', () => {
    expect(parseColour('rgba(30, 30, 34, 0.93)')).toEqual([30 / 255, 30 / 255, 34 / 255, 0.93]);
    expect(parseColour('rgb(255 255 255 / 62%)')).toEqual([1, 1, 1, 0.62]);
    expect(parseColour('rgb(0, 0, 0)')).toEqual([0, 0, 0, 1]);
    expect(parseColour('color(display-p3 1 1 1)')).toBeNull();
  });
});
