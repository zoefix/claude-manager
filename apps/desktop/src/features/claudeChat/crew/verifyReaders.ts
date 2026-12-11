// Verification and a task that makes no progress, as the pilot is told of them
// (`crew/news/verify_text.rs`), read back as `crates/cm-crew-news` reads them for the phone.
import { at, type Reader, TITLE } from './newsReaders';

export const VERIFY_READERS: readonly Reader[] = [
  [
    new RegExp(`^(.+?) is verifying ${TITLE}, round (\\d+) of 3\\.$`),
    (match) => ({
      kind: 'verify',
      step: 'started',
      verifier: at(match, 1),
      title: at(match, 2),
      round: Number(match[3]),
    }),
  ],
  [
    new RegExp(
      `^${TITLE} waits for its verifier (.+), which has no free seat; nobody else takes it\\.$`,
    ),
    (match) => ({ kind: 'verify', step: 'waiting', verifier: at(match, 2), title: at(match, 1) }),
  ],
  [
    new RegExp(`^(.+?) verified ${TITLE}: ready\\.$`),
    (match) => ({ kind: 'verify', step: 'passed', verifier: at(match, 1), title: at(match, 2) }),
  ],
  [
    new RegExp(`^(.+?) sent ${TITLE} back to (.+) with its comments, round (\\d+) of 3\\.$`),
    (match) => ({
      kind: 'verify',
      step: 'sent_back',
      verifier: at(match, 1),
      title: at(match, 2),
      member: at(match, 3),
      round: Number(match[4]),
    }),
  ],
  [
    new RegExp(`^(.+?)'s verification of ${TITLE} needs your judgment\\.$`),
    (match) => ({ kind: 'verify', step: 'to_lead', verifier: at(match, 1), title: at(match, 2) }),
  ],
  [
    new RegExp(
      `^(.+?) has gone (\\d+) turns on ${TITLE} without changing a file, committing or reporting\\.$`,
    ),
    (match) => ({
      kind: 'noProgress',
      member: at(match, 1),
      title: at(match, 3),
      turns: Number(match[2]),
    }),
  ],
];
