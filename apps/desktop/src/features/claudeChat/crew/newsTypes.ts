// What a piece of the daemon's news says (`newsLines.ts`): its kind and what it names, the
// words that came with it, and the pieces of one message.

export type NewsLabel =
  | 'question'
  | 'options'
  | 'command'
  | 'why'
  | 'conclusion'
  | 'forLead'
  | 'forBoss'
  | 'report'
  | 'detail'
  | 'lastLines'
  | 'watched'
  | 'seen'
  | 'note'
  | 'sentTo'
  | 'notSent'
  | 'step'
  | 'files'
  | 'reason'
  | 'answer'
  | 'summary'
  | 'disks'
  | 'paths'
  | 'post'
  | 'scriptNew'
  | 'scriptSame'
  | 'scriptChanged'
  | 'scriptLines'
  | 'changes'
  | 'rule';

/** Words that came with a piece of news: a member's, a program's, the person's. */
export interface NewsPart {
  /** What they are; none where they are only as they came. */
  label: NewsLabel | null;
  text: string;
}

export type NewsDone = 'done' | 'unverified' | 'waiting_external' | 'needs_decision' | 'failed';
/** Why a rejected hand-in did not go back to its member. */
export type NewsKept = 'rounds' | 'gone' | 'unavailable' | 'failed';
export type NewsStop =
  | 'quiet'
  | 'exited'
  | 'error'
  | 'refused'
  | 'cannot_start'
  | 'by_you'
  | 'update'
  | 'other';

/** Why a board question is the pilot's (`docs/crew-board.md`). */
export type NewsPassUp =
  | 'named'
  | 'cannot_answer'
  | 'unanswered'
  | 'withdrawn'
  | 'too_long'
  | 'lead_only'
  | 'by_you';

/** Who wrote on the board when it was no member: the person, the pilot or Claude Manager. */
export type NewsRole = 'you' | 'pilot' | 'system';

/** Who is at a limit: an account and its members, or one model family of it. */
export interface NewsRest {
  worker: string;
  members: string[];
  /** The model family whose limit it is, when only its tasks rest. */
  family?: string;
  /** The account's cards on other model families, which keep working. */
  others?: string[];
  count: number;
}

export type NewsSaid =
  | { kind: 'question' | 'approval' | 'approvalSame'; member: string; title: string }
  | {
      kind: 'done';
      how: NewsDone;
      member: string;
      title: string;
      variant?: number;
      of?: number;
      verdict?: string;
      comments?: number;
    }
  | { kind: 'stopped'; reason: NewsStop; member: string; title: string }
  /** A plugin stopped a task: not the person, and not the pilot. `plugin` is its name. */
  | { kind: 'stoppedByPlugin'; plugin: string; member: string; title: string }
  | { kind: 'stuckGone'; title: string; member: string }
  | { kind: 'stuckDiscarded'; title: string; count: number }
  | ({ kind: 'resting'; until: string } & NewsRest)
  | ({ kind: 'restingUnknown' | 'unavailable' | 'memberBack' } & NewsRest)
  | { kind: 'lineupApplied'; cards: string }
  | {
      kind:
        | 'lineupDismissed'
        | 'paused'
        | 'resumed'
        | 'jobStopped'
        | 'jobUnknown'
        | 'watchMet'
        | 'watchCancelled'
        | 'watchMissed'
        | 'userAnswered'
        | 'userDismissed'
        | 'disksLow';
    }
  /** A plugin paused or resumed all work, or cancelled what the pilot watched, by its name. */
  | { kind: 'pausedByPlugin' | 'resumedByPlugin' | 'watchCancelledByPlugin'; plugin: string }
  | { kind: 'movedIn'; title: string; count: number }
  | { kind: 'watchAgain' | 'watchEnded'; count: number }
  | { kind: 'jobExited'; code: number }
  | { kind: 'handInMerged'; title: string; commit?: string }
  | { kind: 'handInRejected' | 'handInWithdrawn' | 'handInWaits' | 'review'; title: string }
  | { kind: 'handInReturned'; title: string; member: string; round: number; of: number }
  | {
      kind: 'handInKept';
      title: string;
      member: string;
      why: NewsKept;
      /** How often it went back already, when that is why. */
      times?: number;
    }
  | { kind: 'silent'; member: string; title: string; minutes: number }
  | {
      kind: 'quota';
      worker: string;
      members: string[];
      percent: number;
      window: 'five_hour' | 'weekly';
      resets?: string;
      isHeld: boolean;
    }
  | {
      kind: 'quotaRunsOut';
      worker: string;
      members: string[];
      window: 'five_hour' | 'weekly';
      /** The model family a window of its own is of. */
      windowName?: string;
      runsOutAt: string;
      resets?: string;
      /** The goal's cards that could take more now, once its line is read. */
      room?: string[];
    }
  | { kind: 'variantsMerged' | 'variantsSettled'; title: string; count: number }
  | { kind: 'outsideScope'; member: string; title: string }
  | { kind: 'chatsBusy'; count: number }
  | {
      kind: 'boardQuestion';
      member: string;
      role?: NewsRole;
      why: NewsPassUp;
      meantFor?: string;
      /** Read from the member's last words, not posted with the tool. */
      fromText?: boolean;
    }
  | { kind: 'boardPost'; member: string; role?: NewsRole; left?: number; fromText?: boolean }
  | { kind: 'boardAnswered'; member: string; role?: NewsRole }
  | { kind: 'boardSettled'; names: string[]; count: number }
  | { kind: 'boardBraked'; turns: number; until: string }
  | { kind: 'boardLine' }
  | { kind: 'boardMerged'; title: string; count: number }
  | { kind: 'boardLanded'; goal: string; into: string; count: number }
  | ({ kind: 'boardOverlap' | 'postOverlap'; one: string; other: string } & NewsFiles)
  | ({ kind: 'postMerged'; title: string; branch: string } & NewsFiles)
  | { kind: 'postGoalMerged' | 'postHandoff'; title: string }
  | ({ kind: 'postLanded'; goal: string; into: string } & NewsFiles)
  | { kind: 'reviewVerdict'; reviewer: string; title: string; verdict?: string; round: number }
  | { kind: 'reviewSentBack'; title: string; comments: number; reviewer: string; round: number }
  | { kind: 'reviewNote' | 'reviewFixed'; title: string; reviewer: string; round: number }
  | { kind: 'reviewRoundsOver'; title: string; reviewer: string }
  | {
      kind: 'verify';
      step: NewsVerifyStep;
      verifier: string;
      title: string;
      /** `sent_back`: the author it went back to. */
      member?: string;
      round?: number;
    }
  | { kind: 'noProgress'; member: string; title: string; turns: number }
  /** A merge of the pilot's: `merged` of the `count` tasks told went in; the others came in its
   * answer first when `isRest`, else its answer was lost. */
  | { kind: 'merges'; merged: number; count: number; isRest: boolean }
  /** The person decided on a rule of 駕駛員's; the rule, as its tool writes it, comes first. */
  | { kind: 'ruleDecided'; rule: string; decision: RuleDecision }
  /** A task that had not started went to a member of the account `to` by itself, as the usage of
   * its own, `worker`, is used up, or nearly. */
  | {
      kind: 'nextAccount';
      title: string;
      worker: string;
      members: string[];
      to: string;
      toMembers: string[];
      isNearly: boolean;
    };

export type RuleDecision = 'confirmed' | 'declined' | 'revoked';

/** How far a task's verification is (`docs/crew-board.md`〈驗證員〉). */
export type NewsVerifyStep = 'started' | 'waiting' | 'passed' | 'sent_back' | 'to_lead';

/** Files a board post names: the first ones, and how many more. */
export interface NewsFiles {
  files: string[];
  moreFiles?: number;
}

export interface NewsEntry {
  /** What it says; null where the daemon's words are not known here. */
  said: NewsSaid | null;
  parts: NewsPart[];
  /** As it came, for one not known here. */
  original: string;
}

export interface NewsLines {
  entries: NewsEntry[];
  /** How many more come in a later message. */
  more: number;
}
