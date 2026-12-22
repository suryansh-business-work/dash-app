/** What the pages of the Estate portal share: where their calls go, records to choose from, and small pieces of a page. */
import {
  canManage, Card, errorMessage, formatMoney, listQuery, Loading, moduleApi, notifyError, notifySuccess, orgApi, Problem, request, SectionHeader, sectionPath, StatusChip,
  useApi, useChoices, usePortal, withQuery, type FormOption, type RecordPage, type Tone,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';

type Query = Record<string, string>;

/** The organization a page is open in: its API, whether the person runs it, and the address after the section. */
export function useDesk(section: string) {
  const { org, session } = usePortal();
  const navigate = useNavigate();
  const { pathname, search } = useLocation();
  const home = sectionPath(org.slug, section);
  return {
    org: org.slug,
    boss: canManage(session, org),
    api: (path: string, query: Query = {}) => withQuery(`${orgApi(org.slug)}/estate/${path}`, new URLSearchParams(Object.entries(query).filter(([, v]) => v !== '')).toString()),
    /** `/o/acme/bookings/b1` gives `['b1']`. */
    parts: pathname.slice(home.length).split('/').filter(Boolean),
    query: new URLSearchParams(search),
    go: (to: string) => void navigate(`${home}${to}`),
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

/** Records of a module as choices, named by `label`. */
export function useOptions(module: string, label = 'name', filters: Query = {}): FormOption[] {
  const { org } = usePortal();
  const { data } = useApi<RecordPage>(withQuery(moduleApi(org.slug, module), listQuery({ filters, pageSize: 200 })));
  return (data?.items ?? []).map((r) => ({ value: r.id, label: String(r.values[label]) }));
}

/** What a load answered, with the states in between. */
export function Loaded<T>({ state, children }: Readonly<{ state: ReturnType<typeof useApi<T>>; children: (data: T) => ReactNode }>) {
  if (state.error) return <Problem error={state.error} retry={state.reload} />;
  return state.data ? <>{children(state.data)}</> : <Loading />;
}

export function Page({ title, description, actions, children }: Readonly<{ title: string; description?: string; actions?: ReactNode; children: ReactNode }>) {
  return <Stack spacing={2}><SectionHeader title={title} description={description} actions={actions} />{children}</Stack>;
}

const TONES: Readonly<Record<string, Tone>> = {
  available: 'good', held: 'warn', reserved: 'info', booked: 'info', sold: 'neutral', 'handed-over': 'good', blocked: 'bad',
  draft: 'neutral', approval: 'warn', approved: 'good', sent: 'info', rejected: 'bad', expired: 'bad', allotted: 'info', agreement: 'info', registered: 'good', possession: 'info',
  cancelled: 'bad', upcoming: 'neutral', due: 'warn', 'partly-paid': 'warn', paid: 'good', waived: 'neutral', received: 'warn', cleared: 'good', bounced: 'bad', refund: 'info',
};
export const tone = (value: string): Tone | undefined => TONES[value];

/** A record's choice (a status) as a coloured label, named as the organization names it. */
export function Choice({ module, field = 'status', value }: Readonly<{ module: string; field?: string; value: string }>) {
  const { label } = useChoices(module, field);
  return <StatusChip label={label(value)} tone={tone(value)} />;
}

/** Fields or cards next to each other where there is room. */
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

/** A list to choose one record from, outside a form (which project a page shows). */
export function Picker({ label, value, options, onChange, none }: Readonly<{ label: string; value: string; options: FormOption[]; onChange: (v: string) => void; none?: string }>) {
  return (
    <TextField select size="small" label={label} value={value} onChange={(e) => onChange(e.target.value)} sx={{ minWidth: 220 }}>
      {none !== undefined && <MenuItem value="">{none}</MenuItem>}
      {options.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
    </TextField>
  );
}

/** The project a page shows: from the address (`?project=`), else the first one. */
export function useProject(section: string, all = false) {
  const desk = useDesk(section);
  const projects = useOptions('projects');
  const chosen = desk.query.get('project') ?? '';
  const project = chosen || (all ? '' : projects[0]?.value ?? '');
  const picker = <Picker label="Project" value={project} options={projects} onChange={(p) => desk.go(`?project=${p}`)} none={all ? 'All projects' : undefined} />;
  return { project, projects, picker };
}
