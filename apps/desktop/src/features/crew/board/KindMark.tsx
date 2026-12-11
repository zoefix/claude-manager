import '../people/memberColors.css';
import {
  BellRing,
  Gavel,
  Hand,
  type LucideIcon,
  MessageCircleQuestion,
  MessageCircleReply,
  MessagesSquare,
  TriangleAlert,
} from 'lucide-react';
import type { CrewPostKind } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './KindMark.module.css';

export const KIND_ICONS: Readonly<Record<CrewPostKind, LucideIcon>> = {
  question: MessageCircleQuestion,
  answer: MessageCircleReply,
  warning: TriangleAlert,
  claim: Hand,
  decision: Gavel,
  system: BellRing,
};

/**
 * What kind a post is, as a small tile in its own color: never the color alone, the icon differs
 * too, and the kind's word stands beside it or in the label. Decorative.
 */
export function KindMark({
  kind,
  size = 'regular',
  className,
}: {
  /** `plain`: a teammate's words of no known kind. */
  kind: CrewPostKind | 'plain';
  size?: 'small' | 'regular' | 'large';
  className?: string;
}) {
  const Icon = kind === 'plain' ? MessagesSquare : KIND_ICONS[kind];
  return (
    <span
      className={classNames(styles.mark, className)}
      data-kind={kind}
      data-size={size}
      aria-hidden="true"
    >
      <Icon />
    </span>
  );
}

/** The kind in a word, on its color: 「警示」. */
export function KindBadge({ kind, label }: { kind: CrewPostKind; label: string }) {
  const Icon = KIND_ICONS[kind];
  return (
    <span className={styles.badge} data-kind={kind}>
      <Icon aria-hidden="true" />
      {label}
    </span>
  );
}
