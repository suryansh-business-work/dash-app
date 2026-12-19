import { canManage, SectionHeader, usePortal, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type BoardAnswer } from './api.ts';
import { ExportButton, type ExportWhat } from './Exports.tsx';
import { when } from './format.ts';
import { BoardFrames } from './Frames.tsx';
import { PeriodNotes } from './Notes.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { Loaded, Records } from './Shared.tsx';

type Props = Readonly<{
  title: string;
  area: ExportWhat | 'testing';
  description: string;
  extra?: string;
  empty: string;
  /** Its numbers are what other portals told: the page says since when. `platform`: about the platform itself, so there are no targets or notes of the organization. */
  told?: 'records' | 'platform';
}>;

const told = {
  records: {
    since: (at: string) => `Counted since ${at}, when Analytics first heard of it. Nothing older is known, and a period is compared only with one that was counted whole.`,
    nothing: 'Nothing was told yet. Numbers appear here as soon as something new is saved in that portal; what it held before is not known.',
  },
  platform: {
    since: (at: string) => `Measured since ${at}. Nothing older is known, and a period is compared only with one that was measured whole. For the platform team only.`,
    nothing: 'Nothing was measured yet. Numbers appear here within an hour after the Tech portal has started. For the platform team only.',
  },
};

/** A business dashboard over a period, compared with the one before or last year's. */
export function Dashboard({ title, area, description, extra = '', empty, told: by }: Props) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const state = useApi<BoardAnswer>(`${analyticsApi(org.slug, `board/${area}`)}?${query}${extra}`);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description={description}
        actions={(
          <>
            <PeriodBar value={period} onChange={setPeriod} compares />
            {area !== 'testing' && <ExportButton what={area} query={query} />}
          </>
        )}
      />
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            {by && <Alert severity="info">{d.since ? told[by].since(when(d.since)) : told[by].nothing}</Alert>}
            {d.board.tiles.every((t) => !t.value && !t.previous) && <Typography variant="body2" color="text.secondary">{empty}</Typography>}
            <BoardFrames page={area} title={title} board={d.board} compare={d.window.compare} query={query} onTarget={by === 'platform' ? undefined : state.reload} />
            {area !== 'testing' && by !== 'platform' && <PeriodNotes query={query} />}
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}

/** Growth funnel: the period's sign-ups followed forward, did they come back, buy, and buy again. */
export function Growth({ title }: Readonly<{ title: string }>) {
  return (
    <Dashboard
      title={title}
      area="growth"
      description="People who signed up in the period, followed forward: came back on another day, bought once, bought again. From your apps' sign_up and purchase events."
      empty="No sign-ups in this period. Send a sign_up event with the person's userId, and purchase when they buy."
    />
  );
}

export function Revenue({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={3}>
      <Dashboard
        title={title}
        area="revenue"
        description="Payments by the day they were made, refunds by the day they were paid back. Invoices marked paid in Finance arrive here on their own."
        empty="No payments in this period yet."
      />
      <Records id="revenue" title="Payments" />
    </Stack>
  );
}

export function Costs({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={3}>
      <Dashboard
        title={title}
        area="costs"
        description="What providers charged: AI models, messaging, email, SMS, calls, cloud and the rest. AI usage logged in the AI portal arrives here on its own."
        empty="No costs in this period yet."
      />
      <Records id="costs" title="Provider costs" />
    </Stack>
  );
}

/** The whole team's time, from the Time Tracker portal. */
export function WorkingTime({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  if (!canManage(session, org)) {
    return (
      <Stack spacing={2}>
        <SectionHeader title={title} />
        <Alert severity="info">Everybody’s working time is for the organization’s owners and admins. Your own hours are in the Time Tracker.</Alert>
      </Stack>
    );
  }
  return (
    <Dashboard
      title={title}
      area="tracker"
      description="Hours worked, targets reached and time away from the computer, as the Time Tracker tells them: a day appears here once it was worked."
      empty="The Time Tracker has told nothing for this period yet."
    />
  );
}

const SUITES = [
  ['all', 'All'],
  ['unit', 'Unit'],
  ['e2e', 'End-to-end'],
  ['stress', 'Stress'],
] as const;

/** Testing: unit coverage, end-to-end runs and stress tests, from the runs your CI records. */
export function Testing({ title }: Readonly<{ title: string }>) {
  const [suite, setSuite] = useState<string>('all');
  return (
    <Stack spacing={3}>
      <Tabs value={suite} onChange={(_, v: string) => setSuite(v)} aria-label="Suite">
        {SUITES.map(([key, label]) => <Tab key={key} value={key} label={label} />)}
      </Tabs>
      <Dashboard
        key={suite}
        title={title}
        area="testing"
        extra={suite === 'all' ? '' : `&suite=${suite}`}
        description="Pass rates, failed tests, coverage of the newest unit run, and stress-test latency. A run still going or cancelled neither passed nor failed."
        empty="No test runs in this period. Record runs from CI in Test runs below."
      />
      <Records id="test-runs" title="Test runs" />
    </Stack>
  );
}
