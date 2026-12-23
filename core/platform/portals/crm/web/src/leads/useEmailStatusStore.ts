import { createEmailStatusStore } from '@dashapp/platform-ui';
import { useMemo } from 'react';
import { emailStatuses, verifyEmail } from './api.ts';

/** The email badges of a lead page or list: statuses read in batches, a check run on demand. */
export function useEmailStatusStore(org: string) {
  return useMemo(() => createEmailStatusStore(
    async (emails) => {
      const a = await emailStatuses(org, emails);
      return Object.fromEntries(Object.entries(a.statuses).map(([k, v]) => [k, v.status]));
    },
    async (email) => {
      await verifyEmail(org, email);
      const a = await emailStatuses(org, [email]);
      return Object.values(a.statuses)[0]?.status ?? 'unknown';
    },
  ), [org]);
}
