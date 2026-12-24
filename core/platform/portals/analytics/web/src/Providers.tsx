import { ApiError, Card, canManage, FormDialog, FormText, notifySuccess, request, ScrollBox, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { useState } from 'react';
import { analyticsApi, type Board, type Window } from './api.ts';
import { when } from './format.ts';
import { PeriodBar, usePeriod } from './Period.tsx';
import { BoardView, Loaded } from './Shared.tsx';

export type Outside = Record<'gaProperty' | 'gaConnection' | 'appleAppId' | 'appleConnection' | 'playPackage' | 'playConnection' | 'sonarProject' | 'sonarBranch' | 'sonarConnection', string>;
type Group = 'google' | 'stores' | 'code';
type Review = { store: string; rating: number | null; title: string; text: string; author: string; at: string; version: string; territory: string; replied: boolean };
type Condition = { metric: string; status: string; actual: string; threshold: string };
type Issue = { type: string; severity: string; message: string; file: string; line: number | null; rule: string };
type GoogleAnswer = { window: Window; board: Board; property: string };
type StoresAnswer = { window: Window; board: Board; reviews: Review[]; problems: Array<{ store: string; error: string }> };
type Pull = { id: string; store: string; at: string; read: number; new: number; error: string };
type CodeAnswer = { project: string; gate: string; conditions: Condition[]; board: Board; issues: Issue[]; analysedAt: string };

const CONNECTION = y.string().trim().default('').matches(/^[A-Za-z0-9_-]{0,64}$/, 'Paste the connection’s id from Integrations, or leave it empty');
const schema = y.object({
  gaProperty: y.string().trim().default('').matches(/^(\d{4,20})?$/, 'The property id is a number, like 312345678'),
  gaConnection: CONNECTION,
  appleAppId: y.string().trim().default('').matches(/^(\d{6,12})?$/, 'The Apple ID of the app is a number, like 1234567890'),
  appleConnection: CONNECTION,
  playPackage: y.string().trim().default('').matches(/^([A-Za-z]\w*(\.[A-Za-z]\w*)+)?$/, 'Write the package name like com.example.app'),
  playConnection: CONNECTION,
  sonarProject: y.string().trim().default('').matches(/^[\w.:-]{0,400}$/, 'Write the project key as SonarQube shows it, without spaces'),
  sonarBranch: y.string().trim().default('').matches(/^[\w./-]{0,255}$/, 'Write the branch name without spaces'),
  sonarConnection: CONNECTION,
});

const FIELDS: Record<Group, Array<[keyof Outside, string, string]>> = {
  google: [['gaProperty', 'GA4 property id', 'Google Analytics: Admin, Property details.'], ['gaConnection', 'Connection id', 'Empty uses the default Analytics connection in Integrations.']],
  stores: [
    ['appleAppId', 'App Store app id', 'App Store Connect: your app, App information, Apple ID.'], ['appleConnection', 'App Store connection id', 'Empty uses the default.'],
    ['playPackage', 'Google Play package', 'Like com.example.app.'], ['playConnection', 'Google Play connection id', 'Empty uses the default.'],
  ],
  code: [['sonarProject', 'SonarQube project key', ''], ['sonarBranch', 'Branch', 'Empty reads the main branch.'], ['sonarConnection', 'Connection id', 'Empty uses the default monitoring connection.']],
};

function SettingsDialog({ group, onClose, onSaved }: Readonly<{ group: Group; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const path = analyticsApi(org.slug, 'outside');
  const now = useApi<Outside>(path);
  return now.data ? <SettingsForm group={group} path={path} values={now.data} onClose={onClose} onSaved={onSaved} /> : null;
}

function SettingsForm({ group, path, values, onClose, onSaved }: Readonly<{ group: Group; path: string; values: Outside; onClose: () => void; onSaved: () => void }>) {
  const form = useSchemaForm(schema, {
    defaultValues: values,
    onSubmit: async (changed) => {
      await request(path, { method: 'PUT', body: { ...values, ...changed } });
      notifySuccess('Saved. The provider is read again.');
      onClose();
      onSaved();
    },
  });
  return (
    <FormDialog title="What Analytics reads" submitLabel="Save" maxWidth="xs" form={form} onClose={onClose}>
      {FIELDS[group].map(([name, label, hint]) => <FormText key={name} name={name} label={label} hint={hint} />)}
    </FormDialog>
  );
}

/** A page of figures read from a provider: what to read, the figures, or what is missing first. */
function ProviderPage<T>({ title, description, group, path, children }: Readonly<{ title: string; description: string; group: Group; path: string; children: (d: T) => ReactNode }>) {
  const { org, session } = usePortal();
  const [editing, setEditing] = useState(false);
  const state = useApi<T>(path);
  const unset = state.error instanceof ApiError && state.error.status === 400;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description={description}
        actions={canManage(session, org) && <Button color="inherit" sx={{ minHeight: 44 }} onClick={() => setEditing(true)}>Choose what is read</Button>}
      />
      {unset ? <Alert severity="info">{state.error!.message} The keys stay in Integrations: connect the provider there.</Alert> : <Loaded state={state}>{children}</Loaded>}
      {editing && <SettingsDialog group={group} onClose={() => setEditing(false)} onSaved={state.reload} />}
    </Stack>
  );
}

/** Google Analytics: the GA4 property's own figures, read through Integrations. */
export function GoogleInsights({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  return (
    <Stack spacing={2}>
      <PeriodBar value={period} onChange={setPeriod} compares />
      <ProviderPage<GoogleAnswer>
        title={title}
        description="Users, sessions, views and engagement as Google Analytics counted them, where they came from and the pages they read. Read from your GA4 property through its connection in Integrations."
        group="google"
        path={`${analyticsApi(org.slug, 'outside/google')}?${query}`}
      >
        {(d) => <BoardView board={d.board} compare={d.window.compare} />}
      </ProviderPage>
    </Stack>
  );
}

const stars = (n: number | null) => (n === null ? '—' : '★'.repeat(Math.round(n)));

/** What the daily reading of the stores brought, or why a store refused it. */
function DailyReadings() {
  const { org } = usePortal();
  const state = useApi<{ pulls: Pull[]; keptDays: number }>(analyticsApi(org.slug, 'outside/stores/log'));
  return (
    <Card title="Daily readings">
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={1}>
            <Typography variant="body2" color="text.secondary">
              {d.pulls.length === 0 ? 'The stores are read once a day. The first reading comes within a day.' : `The stores are read once a day. Readings of the last ${d.keptDays} days are kept.`}
            </Typography>
            {d.pulls.length > 0 && (
              <ScrollBox label="Daily readings">
                <Table size="small" aria-label="Daily readings">
                  <TableHead><TableRow><TableCell>When</TableCell><TableCell>Store</TableCell><TableCell>Result</TableCell><TableCell align="right">Reviews read</TableCell><TableCell align="right">New</TableCell></TableRow></TableHead>
                  <TableBody>
                    {d.pulls.map((p) => (
                      <TableRow key={p.id}>
                        <TableCell>{when(p.at)}</TableCell>
                        <TableCell>{p.store}</TableCell>
                        <TableCell><StatusChip label={p.error ? 'Failed' : 'Read'} tone={p.error ? 'bad' : 'good'} /> {p.error}</TableCell>
                        <TableCell align="right">{p.read}</TableCell>
                        <TableCell align="right">{p.new}</TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>
            )}
          </Stack>
        )}
      </Loaded>
    </Card>
  );
}

/** App stores: ratings and reviews of your apps in the App Store and Google Play. */
export function StoreInsights({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  return (
    <Stack spacing={2}>
      <PeriodBar value={period} onChange={setPeriod} compares />
      <ProviderPage<StoresAnswer>
        title={title}
        description="How people rate your apps and what they write, from the App Store and Google Play through their connections in Integrations. Google Play gives only the last week’s reviews; the stars of older ones are kept from the day the apps were named here. Downloads are under App downloads."
        group="stores"
        path={`${analyticsApi(org.slug, 'outside/stores')}?${query}`}
      >
        {(d) => (
          <Stack spacing={2}>
            {d.problems.map((p) => <Alert key={p.store} severity="warning">{p.store}: {p.error}</Alert>)}
            <BoardView board={d.board} compare={d.window.compare} />
            <Card title="Newest reviews">
              {d.reviews.length === 0 ? <Typography variant="body2" color="text.secondary">No review yet.</Typography> : (
                <Stack spacing={1.5}>
                  {d.reviews.map((r) => (
                    <Stack key={`${r.store}${r.at}${r.author}`} spacing={0.25}>
                      <Typography variant="subtitle2">{stars(r.rating)} {r.title} <StatusChip label={r.store === 'apple' ? 'App Store' : 'Google Play'} tone="neutral" /> {r.replied && <StatusChip label="Answered" tone="good" />}</Typography>
                      {r.text && <Typography variant="body2">{r.text}</Typography>}
                      <Typography variant="caption" color="text.secondary">{[r.author, when(r.at), r.version, r.territory].filter(Boolean).join(' · ')}</Typography>
                    </Stack>
                  ))}
                </Stack>
              )}
            </Card>
            <DailyReadings />
          </Stack>
        )}
      </ProviderPage>
    </Stack>
  );
}

/** Code quality: what SonarQube measured of your project now. */
export function CodeQuality({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <ProviderPage<CodeAnswer>
      title={title}
      description="The quality gate, bugs, vulnerabilities, code smells, coverage and the worst open issues of your project, as SonarQube measured it last. Read through the SonarQube connection in Integrations."
      group="code"
      path={analyticsApi(org.slug, 'outside/code')}
    >
      {(d) => (
        <Stack spacing={2}>
          <Typography variant="body2">
            Quality gate of {d.project}: <StatusChip label={d.gate === 'OK' ? 'Passed' : d.gate === 'ERROR' ? 'Failed' : (d.gate || 'Not computed')} tone={d.gate === 'OK' ? 'good' : d.gate === 'ERROR' ? 'bad' : 'neutral'} />
            {d.analysedAt && ` · analysed ${when(d.analysedAt)}`}
          </Typography>
          {d.conditions.length > 0 && (
            <Card title="Conditions of the gate">
              <ScrollBox label="Conditions of the gate">
                <Table size="small" aria-label="Conditions of the gate">
                  <TableHead><TableRow><TableCell>Measure</TableCell><TableCell>Now</TableCell><TableCell>Limit</TableCell><TableCell>Status</TableCell></TableRow></TableHead>
                  <TableBody>{d.conditions.map((c) => <TableRow key={c.metric}><TableCell>{c.metric}</TableCell><TableCell>{c.actual}</TableCell><TableCell>{c.threshold}</TableCell><TableCell>{c.status}</TableCell></TableRow>)}</TableBody>
                </Table>
              </ScrollBox>
            </Card>
          )}
          <BoardView board={d.board} />
          <Card title="Worst open issues">
            {d.issues.length === 0 ? <Typography variant="body2" color="text.secondary">No open issue.</Typography> : (
              <ScrollBox label="Worst open issues">
                <Table size="small" aria-label="Worst open issues">
                  <TableHead><TableRow><TableCell>Severity</TableCell><TableCell>Type</TableCell><TableCell>Issue</TableCell><TableCell>Where</TableCell></TableRow></TableHead>
                  <TableBody>
                    {d.issues.map((i, n) => (
                      <TableRow key={`${i.file}${i.line}${n}`}><TableCell>{i.severity}</TableCell><TableCell>{i.type}</TableCell><TableCell>{i.message}</TableCell><TableCell>{i.line ? `${i.file}:${i.line}` : i.file}</TableCell></TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>
            )}
          </Card>
        </Stack>
      )}
    </ProviderPage>
  );
}
