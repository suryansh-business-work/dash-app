import { Alert, Box, Button, Card, CardContent, Link, Skeleton, Stack, Tooltip, Typography } from '@mui/material';
import type { ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { ORG_STATES, type Growth, type OrgState } from '../../server/platform/growthRules.ts';
import { useApi } from '../api.ts';
import { CardGrid, Page } from '../components/Page.tsx';

const STATES: Record<OrgState, string> = { open: 'Open', trial: 'On trial', pastDue: 'Payment late', ended: 'Plan ended', suspended: 'Suspended' };
const SHOWN = 10;
const number = (value: number) => value.toLocaleString(navigator.language);
const monthName = (month: string, options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(navigator.language, { ...options, timeZone: 'UTC' }).format(new Date(`${month}-01T00:00:00Z`));
const countryNames = new Intl.DisplayNames(navigator.language, { type: 'region' });

/** How organizations and people grow. Super-admins only. */
export function GrowthPage() {
  const { data, error, reload } = useApi<Growth>('/platform/growth');
  return (
    <Page title="Growth" description="Organizations and people on this platform. Deleted organizations are not counted.">
      {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={420} />}
      {data && <Figures data={data} />}
    </Page>
  );
}

function Figures({ data }: Readonly<{ data: Growth }>) {
  const known = data.countries.slice(0, SHOWN);
  const rest = data.countries.slice(SHOWN).reduce((all, { count }) => all + count, 0);
  return (
    <>
      <Box component="dl" sx={{ m: 0, display: 'grid', gridTemplateColumns: { xs: 'repeat(2, minmax(0, 1fr))', md: 'repeat(4, minmax(0, 1fr))' }, gap: { xs: 1.5, md: 3 } }}>
        <Tile label="Organizations" value={data.organizations} />
        <Tile label="New in 30 days" value={data.fresh} />
        <Tile label="People in organizations" value={data.people} />
        <Tile label="Accounts" value={data.accounts} />
      </Box>
      <Part title="New organizations per month"><Months months={data.months} /></Part>
      <CardGrid sx={{ alignItems: 'start' }}>
        <Part title="By state"><Bars rows={ORG_STATES.map((state) => ({ key: state, label: STATES[state], value: data.states[state] }))} /></Part>
        <Part title="By country">
          <Bars rows={[...known.map(({ country, count }) => ({ key: country, label: country ? countryNames.of(country) ?? country : 'Not said', value: count })), ...(rest > 0 ? [{ key: 'rest', label: 'Other countries', value: rest }] : [])]} />
        </Part>
        <Part title="Largest by people">
          <Bars rows={data.largest.map(({ slug, name, people }) => ({ key: slug, label: <Link component={RouterLink} to={`/organizations/${slug}`} color="inherit">{name}</Link>, value: people }))} />
        </Part>
      </CardGrid>
    </>
  );
}

function Tile({ label, value }: Readonly<{ label: string; value: number }>) {
  return (
    <Card>
      <CardContent>
        <Typography component="dt" variant="body2" color="text.secondary">{label}</Typography>
        <Typography component="dd" variant="h4" sx={{ m: 0 }}>{number(value)}</Typography>
      </CardContent>
    </Card>
  );
}

function Part({ title, children }: Readonly<{ title: string; children: ReactNode }>) {
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3" sx={{ mb: 2 }}>{title}</Typography>
        {children}
      </CardContent>
    </Card>
  );
}

/** A list with a bar for each value; every value is written, so it is its own table. */
function Bars({ rows }: Readonly<{ rows: Array<{ key: string; label: ReactNode; value: number }> }>) {
  const most = Math.max(1, ...rows.map((row) => row.value));
  if (rows.length === 0) return <Typography color="text.secondary">Nothing to show yet.</Typography>;
  return (
    <Stack component="ul" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
      {rows.map(({ key, label, value }) => (
        <Box component="li" key={key}>
          <Stack direction="row" spacing={2} sx={{ justifyContent: 'space-between' }}>
            <Typography variant="body2" component="span" sx={{ overflowWrap: 'anywhere' }}>{label}</Typography>
            <Typography variant="body2" component="span" sx={{ fontWeight: 600 }}>{number(value)}</Typography>
          </Stack>
          <Box aria-hidden sx={{ height: 8, mt: 0.5, width: `${(value / most) * 100}%`, bgcolor: 'secondary.main', borderRadius: '0 4px 4px 0' }} />
        </Box>
      ))}
    </Stack>
  );
}

const PLOT = 160;

/** A column for each month. The number is on the highest one and the newest one; the others say it when pointed at. */
function Months({ months }: Readonly<{ months: Growth['months'] }>) {
  const most = Math.max(1, ...months.map(({ count }) => count));
  const highest = months.findIndex(({ count }) => count === most);
  return (
    <Box component="ol" sx={{ m: 0, p: 0, listStyle: 'none', display: 'flex', gap: '2px' }}>
      {months.map(({ month, count }, i) => {
        const said = `${monthName(month, { month: 'long', year: 'numeric' })}: ${number(count)}`;
        return (
          <Tooltip key={month} title={said} enterTouchDelay={0}>
            <Box component="li" tabIndex={0} aria-label={said} sx={{ flex: '1 1 0', minWidth: 0, textAlign: 'center' }}>
              <Stack aria-hidden sx={{ height: PLOT + 24, justifyContent: 'flex-end', alignItems: 'center', borderBottom: 1, borderColor: 'divider' }}>
                {(i === highest || i === months.length - 1) && <Typography variant="caption" sx={{ fontWeight: 600 }}>{number(count)}</Typography>}
                <Box sx={{ width: '100%', maxWidth: 32, height: (count / most) * PLOT, bgcolor: 'secondary.main', borderRadius: '4px 4px 0 0' }} />
              </Stack>
              <Typography aria-hidden variant="caption" color="text.secondary" component="span" sx={{ display: { xs: i % 3 === 2 ? 'block' : 'none', sm: 'block' }, whiteSpace: 'nowrap' }}>
                {monthName(month, { month: 'short' })}
              </Typography>
            </Box>
          </Tooltip>
        );
      })}
    </Box>
  );
}
