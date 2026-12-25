import type { ComponentPropsWithoutRef } from 'react';
import type { TeamMemberRef } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { plainName } from '../model/workers';
import styles from './WorkerName.module.css';

interface Props extends Omit<ComponentPropsWithoutRef<'span'>, 'children'> {
  worker: TeamMemberRef;
  name: string;
  /** What stands before it on the line, such as the card's own name. */
  before?: string | undefined;
}

/**
 * Who does a card's work, on one line: where there is no room for all of it the account's name
 * gives way, never whose agent it is, which alone tells an account's two apart. `data-fits` is on
 * the part that may be cut, for whoever measures it.
 */
export function WorkerName({ worker, name, before, className, ...props }: Props) {
  const account = plainName({ worker, name });
  const whose = name.slice(account.length).trimStart();
  const start = [before, account].filter(Boolean).join(' · ');
  if (!whose) {
    return (
      <span {...props} className={className} data-fits="">
        {start}
      </span>
    );
  }
  return (
    <span {...props} className={classNames(className, styles.name)}>
      <span className={styles.start} data-fits="">
        {start}
      </span>{' '}
      <span className={styles.whose}>{whose}</span>
    </span>
  );
}
