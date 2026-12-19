/** Hours of the team over some days: who worked how much, on what and with which apps, also as PDF and CSV. */
import { Card, type DataColumn, DataTable, dates, PartsChart, sectionPath, t, TrendChart, UrlTabs, useApi, useParam, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { api, type Report, type Roster } from './api.ts';
import { ProjectLog } from './ProjectLog.tsx';
import { BREAKS, Files, Frame, hours, inHours, Loaded, percent, PeriodBar, PersonPick, presenceText, type Range, rangeOf } from './common.tsx';
import { Totals } from './MonthHours.tsx';

type Person = Report['people'][number];
const MOST_PARTS = 10;

function PersonTable({ people, month }: Readonly<{ people: Person[]; month: string }>) {
  const { org } = usePortal();
  const navigate = useNavigate();
  const time = (field: 'workedMs' | 'offComputerMs' | 'targetMs' | 'missingMs' | 'overMs' | 'idleMs', header: string, hidden = false): DataColumn<Person> => ({
    field: `total.${field}`, header, type: 'number', align: 'right', hidden, render: (p) => hours(p.total[field]), exportValue: (p) => inHours(p.total[field]),
  });
  const columns: DataColumn<Person>[] = [
    { field: 'name', header: t('Person'), hideable: false, minWidth: 140 },
    { field: 'email', header: t('Email'), hidden: true },
    time('workedMs', t('Worked')), time('targetMs', t('Expected')), time('missingMs', t('Missing')), time('overMs', t('More')),
    time('offComputerMs', t('Away from the computer')), time('idleMs', t('Idle'), true),
    ...BREAKS.map((state): DataColumn<Person> => ({
      field: `total.breaks.${state}`, header: presenceText(state), type: 'number', align: 'right', hidden: true, render: (p) => hours(p.total.breaks[state]), exportValue: (p) => inHours(p.total.breaks[state]),
    })),
    { field: 'total.activity', header: t('Activity'), type: 'number', align: 'right', render: (p) => percent(p.total.activity) },
  ];
  return (
    <DataTable
      tableId="tracker-report" ariaLabel={t('Hours per person')} columns={columns} rows={people} getRowId={(p) => p.email} rowLabel={(p) => p.name}
      defaultSort={{ field: 'total.workedMs', dir: 'desc' }} emptyText={t('Nobody has tracking access yet. An owner or admin gives it on the People page.')}
      onRowClick={(p) => void navigate(`${sectionPath(org.slug, 'activity')}?person=${encodeURIComponent(p.email)}&month=${month}`)}
    />
  );
}

function Shown({ report }: Readonly<{ report: Report }>) {
  const parts = (list: Report['projects']) => list.slice(0, MOST_PARTS).map((p) => ({ label: p.name || t('No project'), value: inHours(p.ms) }));
  const unit = (h: number) => hours(h * 3_600_000);
  return (
    <Stack spacing={2}>
      <Totals total={report.total} />
      <Card>
        <TrendChart
          title={t('Hours per day')} type="bar" labels={report.days.map((d) => d.day)}
          series={[
            { key: 'active', label: t('At the computer'), data: report.days.map((d) => inHours(d.activeMs)) },
            { key: 'away', label: t('Away from the computer'), data: report.days.map((d) => inHours(d.offComputerMs)) },
          ]}
        />
      </Card>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { md: 'repeat(2, minmax(0, 1fr))' } }}>
        <Card><PartsChart title={t('Hours per project')} parts={parts(report.projects)} format={unit} /></Card>
        <Card><PartsChart title={t('Hours per app')} parts={parts(report.apps)} format={unit} /></Card>
      </Box>
      <PersonTable people={report.people} month={report.to.slice(0, 7)} />
    </Stack>
  );
}

function Asked() {
  const { org } = usePortal();
  // The emailed report opens its own days.
  const [from] = useParam('from');
  const [to] = useParam('to');
  const [range, setRange] = useState<Range>(() => (dates.isDay(from ?? '') && dates.isDay(to ?? '') ? { from: from!, to: to! } : rangeOf('month')));
  const [person, setPerson] = useState('');
  const people = useApi<Roster>(api(org.slug, 'people'));
  const query = { ...range, person };
  const state = useApi<Report>(api(org.slug, 'reports/hours', query));
  return (
    <Stack spacing={2}>
      <PeriodBar range={range} onRange={setRange}>
        <PersonPick people={people.data?.people ?? []} value={person} onChange={setPerson} all={t('Everybody')} />
        <Files path="reports/hours" query={query} name="hours" />
      </PeriodBar>
      <Loaded state={state}>{(report) => (
        <UrlTabs label={t('Report')} items={[
          { value: 'hours', label: t('Hours'), content: <Shown report={report} /> },
          { value: 'project', label: t('One project'), content: <ProjectLog range={range} projects={report.projects.filter((p) => p.id)} /> },
        ]} />
      )}</Loaded>
    </Stack>
  );
}

export function Reports({ title }: Readonly<{ title: string }>) {
  return <Frame title={title} need="lead" description={t('Hours of the people whose time you manage, against what is expected.')}>{() => <Asked />}</Frame>;
}
