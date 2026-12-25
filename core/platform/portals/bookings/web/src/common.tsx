/** What the pages of the Bookings portal share: how moments are written, where a page's calls go, and small pieces of a page. */
import {
  canManage, dateTimeText, formatMoney, listQuery, moduleApi, orgApi, request, sectionPath, StatusChip,
  uiLocale, useApi, useChoices, usePortal, withQuery, type FormOption, type RecordPage, type Tone,
} from '@dashapp/platform-ui';
import { useLocation, useNavigate } from 'react-router-dom';
import type { Average } from './api.ts';

export { act, Line, Lines, Loaded, Page, Side } from '@dashapp/platform-ui';

// ---- Moments ----

/** What the clock on the wall of `zone` shows: `2027-03-28T18:30`. */
export const wall = (iso: string, zone: string): string =>
  new Intl.DateTimeFormat('sv-SE', { timeZone: zone, dateStyle: 'short', timeStyle: 'short' }).format(new Date(iso)).replace(' ', 'T');

/** A moment where it happens, written as the organization writes dates. */
export const when = (iso: string, zone: string): string => (iso ? dateTimeText(new Date(wall(iso, zone))) : '—');

const inZone = (options: Intl.DateTimeFormatOptions) => (iso: string, zone: string): string => new Intl.DateTimeFormat(uiLocale(), { ...options, timeZone: zone }).format(new Date(iso));
export const clock = inZone({ timeStyle: 'short' });
/** "Monday, 1 March 2027" */
export const longDay = inZone({ dateStyle: 'full' });
/** A day of the calendar the same way. */
export const dayText = (day: string): string => longDay(`${day}T12:00:00Z`, 'UTC');
/** "10:00 – 11:30", with the second day when it ends after midnight. */
export const span = (from: string, until: string, zone: string): string =>
  `${clock(from, zone)} – ${wall(from, zone).slice(0, 10) === wall(until, zone).slice(0, 10) ? clock(until, zone) : when(until, zone)}`;

// ---- Where a page's calls go ----

type Query = Record<string, string | number>;

/** The organization a page is open in: its API, whether the person runs it, and the address after the section. */
export function useDesk(section = 'bookings') {
  const { org, session } = usePortal();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const home = sectionPath(org.slug, section);
  return {
    org: org.slug,
    boss: canManage(session, org),
    home,
    api: (path: string, query: Query = {}) => {
      const filled = Object.entries(query).filter(([, v]) => v !== '').map(([k, v]) => [k, String(v)]);
      return withQuery(`${orgApi(org.slug)}/bookings/${path}`, new URLSearchParams(filled).toString());
    },
    /** `/o/acme/bookings/b1/…` gives `['b1', …]`. */
    parts: pathname.slice(home.length).split('/').filter(Boolean),
    go: (to: string) => void navigate(`${home}${to}`),
    /** To another section of the portal. */
    open: (other: string, to = '') => void navigate(`${sectionPath(org.slug, other)}${to}`),
  };
}

export const send = <T,>(method: 'POST' | 'PUT', path: string, body: unknown = {}): Promise<T> => request<T>(path, { method, body });

/** The first hundred records of a module as choices. */
export function useOptions(module: string, filters: Record<string, string> = {}): FormOption[] {
  const { org } = usePortal();
  const { data } = useApi<RecordPage>(withQuery(moduleApi(org.slug, module), listQuery({ filters, pageSize: 100 })));
  return (data?.items ?? []).map((r) => ({ value: r.id, label: String(r.values.name ?? r.values.title) }));
}

// ---- Pieces of a page ----

const TONES: Readonly<Record<string, Tone>> = {
  pending: 'warn', confirmed: 'good', 'no-show': 'bad', cancelled: 'bad', published: 'good', completed: 'info', unpaid: 'warn', part: 'warn', paid: 'good', waiting: 'warn', offered: 'info', approved: 'good', denied: 'bad',
};

/** A record's choice (a status, a kind) as a coloured label, named as the organization names it. */
export function Choice({ module = 'bookings', field = 'status', value }: Readonly<{ module?: string; field?: string; value: string }>) {
  const { label } = useChoices(module, field);
  return <StatusChip label={label(value)} tone={TONES[value]} />;
}

export const money = (amount: number): string => formatMoney(amount);
/** `1 h 30 min` */
export const length = (minutes: number): string => [minutes >= 60 && `${Math.floor(minutes / 60)} h`, minutes % 60 > 0 && `${minutes % 60} min`].filter(Boolean).join(' ');
export const lengthOptions = (all: readonly number[]): FormOption[] => all.map((n) => ({ value: String(n), label: length(n) }));
/** Addresses typed one on each line, or with commas between them. */
export const emails = (typed: string): string[] => typed.split(/[\s,;]+/).filter(Boolean);
/** "4.5 of 5", or a dash without any. */
export const stars = ({ average, count }: Average): string => (count > 0 ? `${average} of 5` : '—');
export const ratings = (n: number): string => (n === 1 ? '1 rating' : `${n} ratings`);
export const people = (n: number): string => (n === 1 ? '1 person' : `${n} people`);
export const free = (price: number, tell: (n: number) => string = money): string => (price > 0 ? tell(price) : 'Free');
