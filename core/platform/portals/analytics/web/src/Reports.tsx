import { canManage, Card, errorMessage, moduleApi, notifyError, notifySuccess, request, ScrollBox, SectionHeader, useConfirm, usePortal, useApi, type PortalRecord, type RecordPage } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type MailRun, type ReportAnswer } from './api.ts';
import { ExportButton, type ExportWhat } from './Exports.tsx';
import { when } from './format.ts';
import { LastRun } from './MailRun.tsx';
import { periodQuery } from './Period.tsx';
import { BoardView, Loaded, Records, useModule } from './Shared.tsx';

const listed = (value: unknown) => (Array.isArray(value) ? value.map(String) : []);
const nameOf = (report: PortalRecord) => String(report.values.name ?? 'Report');

/** A saved report: its dashboards with the figures of now. */
function OpenReport({ report, onClose }: Readonly<{ report: PortalRecord; onClose: () => void }>) {
  const { org } = usePortal();
  const state = useApi<ReportAnswer>(analyticsApi(org.slug, `reports/${encodeURIComponent(report.id)}`));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="lg" aria-labelledby="report-title">
      <DialogTitle id="report-title">{nameOf(report)}</DialogTitle>
      <DialogContent dividers>
        <Loaded state={state}>
          {(d) => (
            <Stack spacing={3}>
              <Typography variant="body2" color="text.secondary">
                {[d.description, `The last ${d.window.days} days, made ${when(d.madeAt)}`].filter(Boolean).join(' · ')}
              </Typography>
              {d.closed?.length ? <Alert severity="info">{`Not open to you: ${d.closed.join(', ')}. An owner or admin can change that under Data access.`}</Alert> : null}
              {d.pages.map((p) => (
                <Stack key={p.area} component="section" spacing={2} aria-label={p.label}>
                  <SectionHeader level={2} title={p.label} actions={<ExportButton what={p.area as ExportWhat} query={periodQuery({ days: d.window.days, platform: 'all' })} />} />
                  <BoardView board={p.board} compare={d.window.compare} />
                </Stack>
              ))}
            </Stack>
          )}
        </Loaded>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

/** Reports: dashboards saved under a name, opened any time and mailed by hand or on a schedule. */
export function Reports({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const confirm = useConfirm();
  const fields = useModule('reports')!.fields;
  const words = (key: string) => new Map(fields.find((f) => f.key === key)!.options!.map((o) => [o.value, o.label]));
  const [areas, schedules] = [words('pages'), words('schedule')];
  const reports = useApi<RecordPage>(`${moduleApi(org.slug, 'reports')}?pageSize=100`);
  const runs = useApi<Record<string, MailRun>>(analyticsApi(org.slug, 'mail-state'));
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const send = async (report: PortalRecord) => {
    const sure = await confirm({ title: `Send ${nameOf(report)} now?`, message: `It goes to ${listed(report.values.recipients).join(', ')}.`, confirmLabel: 'Send' });
    if (!sure) return;
    setBusy(report.id);
    try {
      const { sent } = await request<{ sent: number }>(analyticsApi(org.slug, `reports/${encodeURIComponent(report.id)}/send`), { method: 'POST' });
      notifySuccess(sent === 1 ? 'One mail is on its way.' : `${sent} mails are on their way.`);
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setBusy(null);
      runs.reload();
    }
  };

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Dashboards saved under a name. Open one for the figures of now, send it, or let it go out on its schedule." />
      <Card title="Open or send">
        <Loaded state={reports}>
          {(page) => page.items.length === 0 ? (
            <Typography variant="body2" color="text.secondary">No reports yet. Add one below and choose its dashboards.</Typography>
          ) : (
            <ScrollBox label="Reports to open">
              <Table size="small" aria-label="Reports to open">
                <TableHead>
                  <TableRow><TableCell>Report</TableCell><TableCell>Dashboards</TableCell><TableCell>Schedule</TableCell><TableCell>Last sent</TableCell><TableCell>Next</TableCell><TableCell /></TableRow>
                </TableHead>
                <TableBody>
                  {page.items.map((r) => {
                    const [pages, to] = [listed(r.values.pages), listed(r.values.recipients)];
                    const name = nameOf(r);
                    return (
                      <TableRow key={r.id}>
                        <TableCell>{name}</TableCell>
                        <TableCell>{pages.map((p) => areas.get(p) ?? p).join(', ') || 'None chosen'}</TableCell>
                        <TableCell>{schedules.get(String(r.values.schedule)) ?? 'On demand'}</TableCell>
                        <TableCell><LastRun run={runs.data?.[r.id]} /></TableCell>
                        <TableCell>{when(runs.data?.[r.id]?.nextAt)}</TableCell>
                        <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>
                          <Button size="small" color="inherit" aria-label={`Open ${name}`} disabled={pages.length === 0} onClick={() => setOpen(r)}>Open</Button>
                          {manager && <Button size="small" color="inherit" aria-label={`Send now: ${name}`} disabled={busy === r.id || pages.length === 0 || to.length === 0} onClick={() => void send(r)}>{busy === r.id ? 'Sending…' : 'Send now'}</Button>}
                        </TableCell>
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </ScrollBox>
          )}
        </Loaded>
      </Card>
      <Records id="reports" title="Saved reports" />
      {open && <OpenReport report={open} onClose={() => setOpen(null)} />}
    </Stack>
  );
}
