import type { ReactNode } from 'react';
import type { InstanceView } from '@/ipc/types';

/**
 * What an account's settings have of one agent is parts of one card, under the same names and in
 * the same order for each: signing in, how it opens, what it starts with, its version. One that
 * has nothing for a part goes without it.
 */
export interface ProviderSettingsProps {
  view: InstanceView;
  /** The card's head, above the parts. */
  head: ReactNode;
  /** For the end of the first part's heading. */
  action?: ReactNode;
}
