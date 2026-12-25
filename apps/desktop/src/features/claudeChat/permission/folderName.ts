import { isWindows } from '@/lib/platform';
import { hostPath } from '../fileLinks';

/** Any folder of Windows: `hostPath` reads from one what computer this is. */
const OF_WINDOWS = 'C:\\';

/**
 * A folder Linux names, as this computer names it. It goes by the computer and not by the
 * conversation's folder, which is Linux's own spelling once the agent said where it is, and
 * which a conversation without a tab does not have.
 */
export const folderName = (guest: string): string =>
  isWindows() ? hostPath(guest, OF_WINDOWS) : guest;
