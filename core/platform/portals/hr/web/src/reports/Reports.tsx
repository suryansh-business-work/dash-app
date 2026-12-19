/** HR reports: choose one, narrow it down, look at the first rows and download all of them as CSV. */
import { Card, DownloadButton, ScrollBox, SectionHeader, useApi, useParam, withQuery } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { hrApi } from '../api.ts';
import { asChoices, Choice, Loaded, NoAccess, useHr } from '../common.tsx';
import { useSettings } from '../people/fields.tsx';

export type Report = { id: string; name: string; about: string; period: boolean; people: boolean };
export type Rows = { name: string; head: string[]; rows: Array<Array<string | number | null>>; total: number };

function Day({ label, value, onChange }: Readonly<{ label: string; value: string; onChange: (day: string) => void }>) {
  return <TextField type="date" size="small" fullWidth label={label} value={value} onChange={(e) => onChange(e.target.value)} slotProps={{ inputLabel: { shrink: true } }} />;
}

function Preview({ org, report }: Readonly<{ org: string; report: Report }>) {
  const { departments } = useSettings(org);
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const [department, setDepartment] = useState('');
  const query = new URLSearchParams(Object.entries({ from, to, department }).filter(([, v]) => v)).toString();
  const path = hrApi(org, `reports/${report.id}`);
  const state = useApi<Rows>(withQuery(path, query));
  return (
    <Card title={report.name}>
      <Stack spacing={1.5}>
        <Typography variant="body2" color="text.secondary">{report.about}</Typography>
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: 'repeat(3, 1fr)' }, gap: 1.5 }}>
          {report.period && <><Day label="From" value={from} onChange={setFrom} /><Day label="To" value={to} onChange={setTo} /></>}
          {report.people && <Choice label="Department" none="All departments" value={department} onChange={setDepartment} options={asChoices(departments)} />}
        </Box>
        <Loaded state={state}>
          {({ name, head, rows, total }) => (
            <>
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography variant="body2" role="status" sx={{ flexGrow: 1 }}>{rows.length < total ? `The first ${rows.length} of ${total} rows. The file has all of them.` : `${total} ${total === 1 ? 'row' : 'rows'}`}</Typography>
                <DownloadButton variant="contained" color="inherit" disabled={total === 0} path={withQuery(path, [query, 'format=csv'].filter(Boolean).join('&'))} fileName={`${report.id}.csv`}>Download CSV</DownloadButton>
              </Stack>
              {rows.length > 0 && (
                <ScrollBox label={name}>
                  <Table size="small" aria-label={name}>
                    <TableHead><TableRow>{head.map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
                    <TableBody>{rows.map((row, i) => <TableRow key={i}>{row.map((cell, at) => <TableCell key={at}>{cell}</TableCell>)}</TableRow>)}</TableBody>
                  </Table>
                </ScrollBox>
              )}
            </>
          )}
        </Loaded>
      </Stack>
    </Card>
  );
}

export function Reports({ title }: Readonly<{ title: string }>) {
  const { org, canAct } = useHr();
  const state = useApi<{ reports: Report[] }>(canAct ? hrApi(org, 'reports') : null);
  const [chosen, setChosen] = useParam('report');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={canAct ? 'Every list of HR as a table and a CSV file. Salaries are in none of them.' : undefined} />
      {canAct ? (
        <Loaded state={state}>
          {({ reports }) => {
            const report = reports.find((r) => r.id === chosen) ?? reports[0]!;
            return (
              <>
                <Choice label="Report" value={report.id} onChange={setChosen} options={reports.map((r) => ({ value: r.id, label: r.name }))} />
                <Preview key={report.id} org={org} report={report} />
              </>
            );
          }}
        </Loaded>
      ) : <NoAccess />}
    </Stack>
  );
}
