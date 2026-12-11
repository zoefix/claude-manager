import { expect, it } from 'vitest';
import type { NewCrewMember } from '@/ipc/types';
import { cardsAfter, verifierBalance } from './balance';

const card = (name: string, patch: Record<string, unknown> = {}): NewCrewMember =>
  ({ name, worker: { account: 'a1' }, ...patch }) as NewCrewMember;
const working = (count: number) => Array.from({ length: count }, (_, at) => card(`成員${at}`));
const verifiers = (count: number) =>
  Array.from({ length: count }, (_, at) => card(`驗證員${at}`, { isVerifier: true }));

it('asks for one verifier for every 2–4 working members, none for fewer than 2', () => {
  expect(verifierBalance([card('駕駛員', { isLead: true }), ...working(1)])).toBeNull();
  expect(verifierBalance(working(2))).toEqual({ kind: 'add', working: 2, min: 1 });
  expect(verifierBalance([...working(4), ...verifiers(1)])).toBeNull();
  expect(verifierBalance([...working(5), ...verifiers(1)])).toEqual({
    kind: 'more',
    working: 5,
    min: 2,
  });
  expect(verifierBalance([...working(3), ...verifiers(2)])).toEqual({
    kind: 'fewer',
    working: 3,
    min: 1,
  });
  expect(verifierBalance([...working(8), ...verifiers(4)])).toBeNull();
  // A lead takes no tasks: it neither works nor verifies.
  expect(
    verifierBalance([card('駕駛員', { isLead: true }), ...working(2), ...verifiers(1)]),
  ).toBeNull();
});

it('counts the project’s cards as a lineup would leave them', () => {
  const members = [
    { ...card('前端'), id: 'm1' },
    { ...card('測試'), id: 'm2' },
    { ...card('審查', { isVerifier: true }), id: 'm3' },
  ] as never[];
  const after = cardsAfter(members, [card('測試', { isVerifier: true }), card('後端')]);
  expect(after.map((each) => each.name)).toEqual(['前端', '審查', '測試', '後端']);
  expect(verifierBalance(after)).toEqual({ kind: 'fewer', working: 2, min: 1 });
  // A card the lineup changes without saying stays what it was.
  const kept = cardsAfter(members, [card('審查'), card('後端')]);
  expect(kept.find((each) => each.name === '審查')?.isVerifier).toBe(true);
  expect(verifierBalance(kept)).toBeNull();
});
