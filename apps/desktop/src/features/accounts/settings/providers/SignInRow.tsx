import type { LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';
import { SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot, type StatusTone } from '@/ui/StatusDot';
import styles from './SignInRow.module.css';

export interface SignInRowProps {
  icon: LucideIcon;
  name: ReactNode;
  /** A short word beside the name, such as which one is in use. */
  tag?: ReactNode;
  /** Whose sign-in it is, and what else is known of it, a line each. */
  lines?: readonly (string | null | undefined)[];
  state?: { text: string; tone: StatusTone } | null;
  /** The one thing to do about it, and what else there is. */
  children?: ReactNode;
  /** Under it, in line with its name. */
  below?: ReactNode;
  'data-engine'?: string;
}

/** One sign-in of an account: what it is, whose, how it stands, and what to do about it. */
export function SignInRow({
  icon: Icon,
  name,
  tag,
  lines,
  state,
  children,
  below,
  ...props
}: SignInRowProps) {
  return (
    <SettingsRow {...props} className={styles.signIn}>
      <div className={styles.row}>
        <span className={styles.tile} aria-hidden="true">
          <Icon />
        </span>
        <div className={styles.words}>
          <p className={styles.name}>
            {name}
            {tag && <span className={styles.tag}>{tag}</span>}
          </p>
          {lines?.map(
            (line) =>
              line && (
                <p key={line} className={styles.line} title={line}>
                  {line}
                </p>
              ),
          )}
        </div>
        {state && (
          <span className={styles.state} data-tone={state.tone}>
            <StatusDot tone={state.tone} size="small" />
            {state.text}
          </span>
        )}
        {children}
      </div>
      {below}
    </SettingsRow>
  );
}

/** What a sign-in row unfolds, in line with its name. */
export function SignInFlow({ children }: { children: ReactNode }) {
  return <div className={styles.flow}>{children}</div>;
}
