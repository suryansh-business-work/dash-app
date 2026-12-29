/** Everything a network tells about one post, asked for when somebody wants to see it: figures, days, places, ages, sources and devices. */
import { formatDate, formatValue, PanelSection, request } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { useRun } from '../common.tsx';

type Row = { name: string | null; gender?: string | null } & Partial<Record<Column, number | null>>;
type Column = 'views' | 'likes' | 'comments' | 'shares' | 'minutes' | 'percent' | 'people';
type Part = 'days' | 'countries' | 'cities' | 'regions' | 'ages' | 'sources' | 'devices';
export type PostInsights = {
  network: string;
  figures: Array<{ key: string; value: number }>;
  /** Of the whole account, where the network tells nothing of one post. */
  audience?: Partial<Record<Part, Row[]>>;
  notes: string[];
} & Partial<Record<Part, Row[]>>;

const FIGURES: Record<string, string> = {
  views: 'Views', plays: 'Plays with repeats', impressions: 'Times shown', reach: 'People reached', viewers: 'Viewers', likes: 'Likes', comments: 'Comments', shares: 'Shares', saves: 'Saves', clicks: 'Clicks',
  interactions: 'Interactions', profileVisits: 'Profile visits', followersGained: 'New followers', minutes: 'Minutes watched', averageSeconds: 'Average seconds watched', averagePercent: 'Average part watched (%)',
};
const COLUMNS: Record<Column, string> = { views: 'Views', likes: 'Likes', comments: 'Comments', shares: 'Shares', minutes: 'Minutes watched', percent: 'Viewers (%)', people: 'People' };
const PARTS: Record<Part, string> = { countries: 'Countries', cities: 'Cities', regions: 'Regions', ages: 'Age and gender', sources: 'How people found it', devices: 'Devices', days: 'The last 28 days' };
const PART_KEYS = Object.keys(PARTS) as Part[];

const number = (n: number) => formatValue(Math.round(n * 10) / 10, 'number');
/** `YT_SEARCH` reads as "Yt search". */
const words = (code: string) => code.charAt(0).toUpperCase() + code.slice(1).toLowerCase().replaceAll('_', ' ');
const COUNTRY = /^[A-Z]{2}$/;

function nameOf(part: Part, { name, gender }: Row): string {
  if (!name) return 'Unknown';
  if (part === 'countries') return COUNTRY.test(name) ? new Intl.DisplayNames('en', { type: 'region' }).of(name)! : name;
  if (part === 'days') return formatDate(name);
  if (part === 'sources' || part === 'devices') return words(name);
  return gender ? `${name}, ${gender}` : name;
}

function Rows({ part, rows, whole }: Readonly<{ part: Part; rows: Row[]; whole?: boolean }>) {
  const columns = (Object.keys(COLUMNS) as Column[]).filter((c) => rows.some((r) => typeof r[c] === 'number'));
  const title = whole ? `${PARTS[part]}, whole account` : PARTS[part];
  return (
    <div>
      <Typography variant="subtitle2" component="h3">{title}</Typography>
      <Table size="small" aria-label={title}>
        <TableHead><TableRow><TableCell>{PARTS[part]}</TableCell>{columns.map((c) => <TableCell key={c} align="right">{COLUMNS[c]}</TableCell>)}</TableRow></TableHead>
        <TableBody>
          {rows.map((r) => (
            <TableRow key={`${r.name} ${r.gender}`}>
              <TableCell>{nameOf(part, r)}</TableCell>
              {columns.map((c) => <TableCell key={c} align="right">{typeof r[c] === 'number' ? number(r[c]) : '—'}</TableCell>)}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  );
}

const shown = (parts: Partial<Record<Part, Row[]>>, whole?: boolean) => PART_KEYS.flatMap((part) => {
  const rows = parts[part] ?? [];
  return rows.length > 0 ? [<Rows key={part} part={part} rows={rows} whole={whole} />] : [];
});

/** `path` is where the server answers for this post; `about` names it for people who do not see the page. */
export function Insights({ path, about }: Readonly<{ path: string; about?: string }>) {
  const [told, setTold] = useState<PostInsights | null>(null);
  const [busy, run] = useRun();
  const label = told ? 'Read again' : 'Detailed insights';
  return (
    <PanelSection title="Insights">
      <Stack spacing={2}>
        <div>
          <Button variant="outlined" disabled={busy} aria-label={about && `${label} of ${about}`} onClick={() => void run(async () => setTold(await request<PostInsights>(path)))}>{busy ? 'Reading…' : label}</Button>
        </div>
        {told && (
          <>
            {told.figures.length > 0 && (
              <Table size="small" aria-label="Insights">
                <TableBody>{told.figures.map((f) => <TableRow key={f.key}><TableCell>{FIGURES[f.key] ?? f.key}</TableCell><TableCell align="right">{number(f.value)}</TableCell></TableRow>)}</TableBody>
              </Table>
            )}
            {shown(told)}
            {shown(told.audience ?? {}, true)}
            {told.notes.map((n) => <Typography key={n} variant="body2" color="text.secondary">{n}</Typography>)}
          </>
        )}
      </Stack>
    </PanelSection>
  );
}
