/** What the pages of the Bookings portal share: how moments are written, where a page's calls go, and small pieces of a page. */
import {
  canManage, Card, dateTimeText, errorMessage, formatMoney, listQuery, Loading, moduleApi, notifyError, notifySuccess, orgApi, Problem, request, SectionHeader, sectionPath, StatusChip,
  uiLocale, useApi, useChoices, usePortal, withQuery, type FormOption, type RecordPage, type Tone,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';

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

/** Runs what a button started and says how it went. Resolves to whether it worked. */
export async function act(work: () => Promise<unknown>, done: string): Promise<boolean> {
  try {
    await work();
    notifySuccess(done);
    return true;
  } catch (error) {
    notifyError(errorMessage(error));
    return false;
  }
}

/** The first hundred records of a module as choices. */
export function useOptions(module: string, filters: Record<string, string> = {}): FormOption[] {
  const { org } = usePortal();
  const { data } = useApi<RecordPage>(withQuery(moduleApi(org.slug, module), listQuery({ filters, pageSize: 100 })));
  return (data?.items ?? []).map((r) => ({ value: r.id, label: String(r.values.name ?? r.values.title) }));
}

// ---- Pieces of a page ----

/** What a load answered, with the states in between. */
export function Loaded<T>({ state, children }: Readonly<{ state: ReturnType<typeof useApi<T>>; children: (data: T) => ReactNode }>) {
  if (state.error) return <Problem error={state.error} retry={state.reload} />;
  return state.data ? <>{children(state.data)}</> : <Loading />;
}

export function Page({ title, description, actions, children }: Readonly<{ title: string; description?: string; actions?: ReactNode; children: ReactNode }>) {
  return <Stack spacing={2}><SectionHeader title={title} description={description} actions={actions} />{children}</Stack>;
}

const TONES: Readonly<Record<string, Tone>> = {
  pending: 'warn', confirmed: 'good', 'no-show': 'bad', cancelled: 'bad', published: 'good', completed: 'info', unpaid: 'warn', part: 'warn', paid: 'good', waiting: 'warn', offered: 'info', approved: 'good', denied: 'bad',
};

/** A record's choice (a status, a kind) as a coloured label, named as the organization names it. */
export function Choice({ module = 'bookings', field = 'status', value }: Readonly<{ module?: string; field?: string; value: string }>) {
  const { label } = useChoices(module, field);
  return <StatusChip label={label(value)} tone={TONES[value]} />;
}

/** Fields next to each other where there is room. */
export const Side = ({ children, columns = 2 }: Readonly<{ children: ReactNode; columns?: number }>) => (
  <Box sx={{ display: 'grid', gap: 2, alignItems: 'start', gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: `repeat(${columns}, minmax(0, 1fr))` } }}>{children}</Box>
);

/** A list of lines, or what stands there while it has none. */
export function Lines({ title, empty, action, children }: Readonly<{ title: string; empty: string; action?: ReactNode; children: ReactNode[] }>) {
  return (
    <Card title={title} action={action}>
      {children.length > 0
        ? <Stack component="ul" aria-label={title} sx={{ listStyle: 'none', m: 0, p: 0, gap: 1.25 }}>{children}</Stack>
        : <Typography variant="body2" color="text.secondary">{empty}</Typography>}
    </Card>
  );
}

/** One line of such a list: what it is, a detail under it, and what can be done at its end. */
export function Line({ main, detail, end }: Readonly<{ main: ReactNode; detail?: ReactNode; end?: ReactNode }>) {
  return (
    <Stack component="li" direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
      <Box sx={{ flex: '1 1 200px', minWidth: 0, overflowWrap: 'anywhere' }}>
        <Typography variant="body2" component="div" sx={{ fontWeight: 600 }}>{main}</Typography>
        {detail && <Typography variant="body2" component="div" color="text.secondary">{detail}</Typography>}
      </Box>
      {end}
    </Stack>
  );
}

export const money = (amount: number): string => formatMoney(amount);
export const people = (n: number): string => (n === 1 ? '1 person' : `${n} people`);
export const free = (price: number, tell: (n: number) => string = money): string => (price > 0 ? tell(price) : 'Free');
