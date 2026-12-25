/**
 * Problem reports: what visitors of the status page and colleagues say is broken. Opening one shows its pictures and
 * the like reports, moves it along with what helped, and makes an incident or an issue from it.
 */
import {
  DetailDrawer, fileUrl, type FileValue, Form, formatDateTime, FormDialog, FormRecordInput, FormSelect, FormSubmit, FormText, KeyValues, type Module, moduleApi, ModuleDataTable,
  notifySuccess, PanelSection, recordApi, recordSchema, request, SectionHeader, useConfirm, useParam, usePortal, useSchemaForm, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { makeFromReport, moveReport, reportPath, reportSummaryPath, str, type ReportDetail, type ReportSummary } from './api.ts';
import { Empty, History, Loaded, Stats, Status, useAct, More } from './common.tsx';
import { REPORT_STATES, reportMoveSchema, SEVERITIES } from './schemas.ts';

const LIVE = ['status-reports'];
/** What a colleague fills in; the rest is set while the report is worked on. */
const ASKED = ['summary', 'severity', 'service', 'page', 'details', 'screenshots'];

export function Reports({ title }: Readonly<{ title: string }>) {
  const { org, definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'status-reports')!;
  const [opened, setOpened] = useParam('report');
  const [adding, setAdding] = useState(false);
  const refetch = useRef<(() => void) | null>(null);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="What visitors of the status page and colleagues say is broken. Closing a report says what helped."
        actions={<Button variant="contained" color="inherit" onClick={() => setAdding(true)}>Report a problem</Button>}
      />
      <Loaded<ReportSummary> path={reportSummaryPath(org.slug)} live={LIVE}>
        {(s) => (
          <>
            <Stats items={[['Open', s.open], ['Being looked into', s.investigating], ['High or critical', s.urgent], ['New in 24 hours', s.newToday]]} />
            {s.services.length > 0 && <Typography variant="body2" color="text.secondary">Reported most in 30 days: {s.services.map((x) => `${x.name} (${x.count})`).join(', ')}</Typography>}
          </>
        )}
      </Loaded>
      <ModuleDataTable module={module} tableId="tech-reports" onRowClick={(r) => setOpened(r.id)} refetchRef={refetch} emptyText="Nobody reported a problem." />
      {adding && <NewReport module={module} onClose={() => setAdding(false)} onDone={() => { setAdding(false); refetch.current!(); }} />}
      <DetailDrawer open={opened !== null} onClose={() => setOpened(null)} title="Problem report" width="md">
        {opened && (
          <Loaded<ReportDetail> path={reportPath(org.slug, opened)}>
            {(d, reload) => (
              <Report
                key={`${d.report.id}:${d.report.version}`} detail={d} open={setOpened}
                reload={() => { reload(); refetch.current!(); }} gone={() => { setOpened(null); refetch.current!(); }}
              />
            )}
          </Loaded>
        )}
      </DetailDrawer>
    </Stack>
  );
}

function Report({ detail: { report: r, similar, history }, open, reload, gone }: Readonly<{ detail: ReportDetail; open: (id: string) => void; reload: () => void; gone: () => void }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const confirm = useConfirm();
  const v = r.values;
  const form = useSchemaForm(reportMoveSchema, {
    defaultValues: { status: str(v.status), severity: str(v.severity), resolution: str(v.resolution) },
    onSubmit: async (move) => {
      await moveReport(org.slug, r.id, { ...move, version: r.version });
      notifySuccess('Saved.');
      reload();
    },
  });
  const remove = async () => {
    const sure = await confirm({ title: 'Delete this report?', message: 'Use this for spam. A report that is solved is better closed, so others find what helped.', confirmLabel: 'Delete', destructive: true });
    if (sure) await act(() => request(`${recordApi(org.slug, 'status-reports', r.id)}?version=${r.version}`, { method: 'DELETE' }).then(gone), 'Deleted.');
  };
  const make = (what: 'incident' | 'issue', label: string) =>
    !v[what] && <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void act(() => makeFromReport(org.slug, r.id, what).then(reload), `The ${what} is made.`)}>{label}</Button>;
  const pictures = Array.isArray(v.screenshots) ? (v.screenshots as FileValue[]) : [];
  return (
    <>
      <PanelSection title={str(v.summary)}>
        <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', mb: 1 }}>{str(v.details) || 'No more was said.'}</Typography>
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
          {pictures.map((p) => (
            <Link key={p.id} href={fileUrl(org.slug, p.id)} target="_blank" rel="noreferrer">
              <Box component="img" src={fileUrl(org.slug, p.id)} alt={p.name} sx={{ height: 120, maxWidth: 240, objectFit: 'cover', borderRadius: 1, display: 'block' }} />
            </Link>
          ))}
        </Stack>
      </PanelSection>
      <PanelSection title="What to do">
        <Form form={form} spacing={1.5}>
          <Stack direction="row" spacing={1}>
            <FormSelect name="status" label="State">{REPORT_STATES.map((s) => <MenuItem key={s} value={s}><Status value={s} /></MenuItem>)}</FormSelect>
            <FormSelect name="severity" label="Severity">{SEVERITIES.map((s) => <MenuItem key={s} value={s}><Status value={s === 'critical' ? 'urgent' : s} /></MenuItem>)}</FormSelect>
          </Stack>
          <FormText name="resolution" label="What helped, or why nothing is done" hint="The person who reported it reads this too." multiline minRows={2} />
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
            <FormSubmit disabled={busy} />
            {make('incident', 'Make an incident')}
            {make('issue', 'Make an issue')}
            <Button color="error" disabled={busy} onClick={() => void remove()}>Delete</Button>
          </Stack>
        </Form>
      </PanelSection>
      <PanelSection title="Details">
        <KeyValues
          items={[
            ['Number', str(v.number)], ['Service', str(v.service)], ['Page or screen', str(v.page)], ['Reported by', str(v.reportedBy)], ['Reported', formatDateTime(r.createdAt)],
            ['Incident', r.refs?.incident?.title], ['Issue', r.refs?.issue?.title], ['Closed', str(v.closedAt) && formatDateTime(str(v.closedAt))],
          ]}
        />
      </PanelSection>
      <PanelSection title="Other open reports of this service">
        {similar.length === 0 && <Empty>No other.</Empty>}
        {similar.map((s) => <Button key={s.id} color="inherit" onClick={() => open(s.id)} sx={{ display: 'block', textAlign: 'left' }}>{str(s.values.summary)}</Button>)}
      </PanelSection>
      <PanelSection title="History"><History lines={history} empty="Nobody worked on it yet." /></PanelSection>
    </>
  );
}

function NewReport({ module, onClose, onDone }: Readonly<{ module: Module; onClose: () => void; onDone: () => void }>) {
  const { org, session } = usePortal();
  const fields = module.fields.filter((f) => ASKED.includes(f.key));
  const form = useSchemaForm(recordSchema(fields), {
    defaultValues: { summary: '', severity: 'medium', service: '', page: '', details: '', screenshots: [] },
    onSubmit: async (said) => {
      const values = Object.fromEntries(Object.entries(said).filter(([, v]) => v !== null));
      await request(moduleApi(org.slug, module.id), { method: 'POST', body: { values: { ...values, reportedBy: session.user.email } } });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Report a problem" submitLabel="Report" onClose={onClose}>
      {fields.filter((f) => f.required).map((f) => <FormRecordInput key={f.key} field={f} module={module.id} />)}
      <More title={t('Where it happened and what you saw')} open>
        {fields.filter((f) => !f.required).map((f) => <FormRecordInput key={f.key} field={f} module={module.id} />)}
      </More>
    </FormDialog>
  );
}
