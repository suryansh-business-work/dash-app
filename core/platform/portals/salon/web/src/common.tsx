/** What the pages of the Salon portal share: how moments and statuses are written, and records of a module. */
import { dateTimeText, listQuery, moduleApi, StatusChip, useApi, useChoices, usePortal, withQuery, type PortalRecord, type RecordPage, type Tone } from '@dashapp/platform-ui';

export const METHODS = [
  { value: 'cash', label: 'Cash' }, { value: 'upi', label: 'UPI' }, { value: 'card', label: 'Card' }, { value: 'online', label: 'Online' }, { value: 'other', label: 'Other' },
];

const TONES: Readonly<Record<string, Tone>> = {
  booked: 'info', confirmed: 'info', arrived: 'warn', 'in-service': 'warn', done: 'good', cancelled: 'bad', 'no-show': 'bad', paid: 'good', package: 'good', partly: 'warn', unpaid: 'warn',
  active: 'good', 'used-up': 'warn', draft: 'warn', approved: 'info',
};

/** A record's choice (a status) as a coloured label, named as the organization names it. */
export function Choice({ module = 'appointments', field = 'status', value }: Readonly<{ module?: string; field?: string; value: unknown }>) {
  const { label } = useChoices(module, field);
  return <StatusChip label={label(String(value))} tone={TONES[String(value)]} />;
}

export const moment = (iso: string): string => dateTimeText(new Date(iso));

const two = (n: number): string => String(n).padStart(2, '0');
/** The day of a moment in the browser's zone, `YYYY-MM-DD`. */
export const dayOf = (at: Date): string => `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}`;
/** `09:05` in the browser's zone. */
export function clock(iso: string): string {
  const at = new Date(iso);
  return `${two(at.getHours())}:${two(at.getMinutes())}`;
}
/** The day `by` days after (or before) a day. */
export function dayAfter(day: string, by: number): string {
  const at = new Date(`${day}T12:00:00`);
  at.setDate(at.getDate() + by);
  return dayOf(at);
}

/** Up to a hundred records of a module, newest first. */
export function useRecords(module: string, field = 'createdAt') {
  const { org } = usePortal();
  const state = useApi<RecordPage>(withQuery(moduleApi(org.slug, module), listQuery({ pageSize: 100, sort: { field, dir: 'desc' } })));
  return { items: state.data?.items ?? [], reload: state.reload };
}

/** The title of a record a `ref` field links to. */
export const refTitle = (r: Pick<PortalRecord, 'refs'>, field: string): string => r.refs?.[field]?.title ?? '';
