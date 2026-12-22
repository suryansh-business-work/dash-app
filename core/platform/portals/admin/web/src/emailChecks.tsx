/** The email check chip next to an address: what the latest check says, or a button to check it now (owners and admins). */
import { createEmailStatusStore, usePortal, type EmailStatus } from '@dashapp/platform-ui';
import { useMemo } from 'react';
import { checkEmail, emailStatuses } from './api.ts';

const KNOWN: readonly string[] = ['verified', 'risky', 'invalid', 'unknown'];
const statusOf = (value: unknown): EmailStatus => (typeof value === 'string' && KNOWN.includes(value) ? (value as EmailStatus) : 'unknown');

/** One store for a page: it asks for the addresses of a table page together, and checks one when somebody clicks "Check". */
export function useEmailChecks() {
  const { org } = usePortal();
  return useMemo(() => createEmailStatusStore(
    async (emails) => {
      const found = await emailStatuses(org.slug, emails);
      return Object.fromEntries(Object.entries(found.statuses).map(([email, s]) => [email, statusOf(s.status)]));
    },
    async (email) => statusOf((await checkEmail(org.slug, email)).record.values.status),
  ), [org.slug]);
}
