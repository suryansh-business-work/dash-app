/** One payroll run: its summary and steps, the salaries with their issues, and the actions its status allows. */
import { Card, KeyValues, StatusChip, useConfirm, dates, errorMessage, formatDate, formatDateTime, formatMoney, OpenRow, ScrollBox, useApi } from '@dashapp/platform-ui';
import ArrowBack from '@mui/icons-material/ArrowBack';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { hrApi, hrDelete, hrPost, num, parseJson, text, type Rec, type RunAnswer, type RunEvent } from '../api.ts';
import { Choice, Loaded, someNames } from '../common.tsx';
import { RUN_EVENT, RUN_STATUS, RUN_TONE, label, picks } from '../labels.ts';
import { MAIL_STATUS, MAIL_TONE, tellSent, type Sent } from '../mails/Emails.tsx';
import { NoteDialog } from '../NoteDialog.tsx';
import { LineDrawer } from './LineDrawer.tsx';
import { IssueChips, SHOW, blockingLines, matching } from './parts.tsx';

type Props = Readonly<{ org: string; id: string; onBack: () => void }>;

export function RunPage({ org, id, onBack }: Props) {
  const state = useApi<RunAnswer>(hrApi(org, `payroll/runs/${encodeURIComponent(id)}`));
  return (
    <Stack spacing={2}>
      <Box><Button color="inherit" startIcon={<ArrowBack />} onClick={onBack}>All payroll runs</Button></Box>
      <Loaded state={state}>{(data) => <RunBody org={org} data={data} reload={state.reload} onDeleted={onBack} />}</Loaded>
    </Stack>
  );
}

function RunBody({ org, data, reload, onDeleted }: Readonly<{ org: string; data: RunAnswer; reload: () => void; onDeleted: () => void }>) {
  const { run, lines, stale = [] } = data;
  const status = text(run, 'status');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [returning, setReturning] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const [q, setQ] = useState('');
  const [show, setShow] = useState('');
  const blocking = blockingLines(lines);
  const shown = matching(lines, q, show);
  const history = parseJson<RunEvent[]>(run.values.history, []);
  const base = `payroll/runs/${encodeURIComponent(run.id)}`;
  const confirm = useConfirm();
  const released = status === 'released';
  const mails = useApi<{ lines: Record<string, { status: string; error: string; to: string; at: string }> }>(released ? hrApi(org, `${base}/payslips/email`) : null);
  const mailed = mails.data?.lines ?? {};
  const unsent = lines.filter((l) => l.values.held !== true && (!mailed[l.id] || mailed[l.id]!.status === 'failed')).length;

  const act = async (action: () => Promise<unknown>, after: () => void = reload) => {
    setBusy(true);
    setProblem(null);
    try {
      await action();
      after();
    } catch (err) {
      setProblem(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };
  const email = async () => {
    const again = unsent === 0;
    const sure = await confirm({
      title: again ? 'Send every payslip again?' : `Email ${unsent} ${unsent === 1 ? 'payslip' : 'payslips'}?`,
      message: 'Everyone gets their own payslip as a PDF at their work email. Salaries on hold are left out.', confirmLabel: 'Send',
    });
    if (sure) await act(async () => tellSent(await hrPost<Sent>(org, `${base}/payslips/email`, { again })), mails.reload);
  };
  const remove = () => {
    if (!window.confirm(`The draft payroll for ${dates.formatMonth(text(run, 'month'))}, its adjustments and holds will be removed. You can prepare the month again.`)) return;
    void act(() => hrDelete(org, base), onDeleted);
  };

  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <Typography variant="h1" sx={{ flexGrow: 1 }}>Payroll for {dates.formatMonth(text(run, 'month'))}</Typography>
        <StatusChip label={label(RUN_STATUS, status)} tone={RUN_TONE[status]} />
      </Stack>
      {status === 'approved' && <Alert severity="info">Approved. Release it to pay the salaries and publish the payslips, or send it back to draft to change anything.</Alert>}
      {status === 'released' && <Alert severity="success">Released: the payslips are on the Employee portal. {text(run, 'paidAt') ? 'Finance paid every salary.' : 'This run is read-only.'}</Alert>}
      {status === 'draft' && blocking.length > 0 && (
        <Alert severity="warning">{blocking.length} {blocking.length === 1 ? 'salary has' : 'salaries have'} an issue that blocks payment. Fix or hold {blocking.length === 1 ? 'it' : 'them'} before approving.</Alert>
      )}
      {stale.length > 0 && (
        <Alert severity="warning">Pay, leave, targets or bank details changed since this run was worked out, for {someNames(stale, 5)}. Recompute it before approving.</Alert>
      )}
      {problem && <Alert severity="error">{problem}</Alert>}
      {mails.error && <Alert severity="warning">Which payslips were emailed could not be loaded: {mails.error.message}</Alert>}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        {status === 'draft' && <>
          <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void act(() => hrPost(org, `${base}/recompute`))}>Recompute</Button>
          <Button variant="contained" color="inherit" disabled={busy || blocking.length > 0 || stale.length > 0} onClick={() => void act(() => hrPost(org, `${base}/approve`))}>Approve</Button>
          <Button variant="outlined" color="error" disabled={busy} onClick={remove}>Delete</Button>
        </>}
        {status === 'approved' && <>
          <Button variant="contained" color="inherit" disabled={busy} onClick={() => void act(() => hrPost(org, `${base}/release`))}>Release</Button>
          <Button variant="outlined" color="inherit" disabled={busy} onClick={() => setReturning(true)}>Send back to draft</Button>
        </>}
        {released && lines.length > 0 && <Button variant="outlined" color="inherit" disabled={busy || !mails.data} onClick={() => void email()}>{unsent === 0 ? 'Email the payslips again' : 'Email the payslips'}</Button>}
      </Stack>
      <Card title="Summary">
        <KeyValues columns={3} items={[
          ['Employees', num(run, 'employees') ?? lines.length], ['On hold', num(run, 'held') ?? 0], ['Gross', formatMoney(num(run, 'gross'))],
          ['Deductions', formatMoney(num(run, 'deductions'))], ['Net pay', formatMoney(num(run, 'net'))], ['Employer cost', formatMoney(num(run, 'employer'))],
          ['Pay date', text(run, 'payOn') && formatDate(text(run, 'payOn'))], ['Approved by', text(run, 'approvedBy')],
          ['Returned with', text(run, 'returnNote')],
          ['All paid', [text(run, 'paidAt') && formatDateTime(text(run, 'paidAt')), text(run, 'payReference')].filter(Boolean).join(' · ')],
        ]} />
      </Card>
      <Card title="Salaries">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>Open a salary to see its breakdown, adjust it, hold it or preview its payslip.</Typography>
        {lines.length === 0 ? <Typography color="text.secondary">Nobody is in this run.</Typography> : (
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ mb: 1 }}>
            <TextField size="small" label="Search by name, code or department" value={q} onChange={(e) => setQ(e.target.value)} sx={{ flexGrow: 1 }} />
            <Choice label="Show" value={show} onChange={setShow} options={picks(SHOW)} none="Everyone" />
          </Stack>
        )}
        {lines.length > 0 && shown.length === 0 && <Typography color="text.secondary">No salary matches.</Typography>}
        {shown.length > 0 && (
          <Paper variant="outlined">
            <ScrollBox label="Salaries">
              <Table size="small" aria-label="Salaries">
                <TableHead><TableRow>{['Employee', 'Department', 'Paid days', 'Unpaid days', 'Gross', 'Deductions', 'Net pay', 'Status'].map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
                <TableBody>
                  {shown.map((l) => (
                    <OpenRow key={l.id} onOpen={() => setOpen(l.id)}>
                      <TableCell>
                        <Typography variant="body2" sx={{ fontWeight: 600 }}>{text(l, 'employeeName')}</Typography>
                        <Typography variant="caption" color="text.secondary">{text(l, 'employeeCode')}</Typography>
                      </TableCell>
                      <TableCell>{text(l, 'department')}</TableCell>
                      <TableCell>{num(l, 'payableDays') ?? ''}</TableCell>
                      <TableCell>{num(l, 'lopDays') ?? ''}</TableCell>
                      <TableCell>{formatMoney(num(l, 'gross'))}</TableCell>
                      <TableCell>{formatMoney(num(l, 'deductions'))}</TableCell>
                      <TableCell>{formatMoney(num(l, 'net'))}</TableCell>
                      <TableCell>
                        <IssueChips line={l} />
                        {mailed[l.id] && <StatusChip label={`Email: ${label(MAIL_STATUS, mailed[l.id]!.status).toLowerCase()}`} tone={MAIL_TONE[mailed[l.id]!.status]} />}
                      </TableCell>
                    </OpenRow>
                  ))}
                </TableBody>
              </Table>
            </ScrollBox>
          </Paper>
        )}
      </Card>
      <Card title="History">
        {history.length === 0 ? <Typography variant="body2" color="text.secondary">Nothing has happened to this run yet.</Typography> : (
          <Stack spacing={0.5}>
            {[...history].reverse().map((h, i) => (
              <Typography key={i} variant="body2">
                <strong>{label(RUN_EVENT, h.action)}</strong> · {h.by}, {formatDateTime(h.at)}{h.note ? ` — ${h.note}` : ''}
              </Typography>
            ))}
          </Stack>
        )}
      </Card>
      {returning && <ReturnDialog org={org} run={run} onClose={() => setReturning(false)} onDone={() => { setReturning(false); reload(); }} />}
      {open && lines.some((l) => l.id === open) && (
        <LineDrawer org={org} run={run} line={lines.find((l) => l.id === open)!} onClose={() => setOpen(null)} onChanged={reload} />
      )}
    </Stack>
  );
}

export function ReturnDialog({ org, run, ...dialog }: Readonly<{ org: string; run: Rec; onClose: () => void; onDone: () => void }>) {
  return (
    <NoteDialog
      {...dialog} title={`Send payroll for ${dates.formatMonth(text(run, 'month'))} back to draft`} description="It cannot be released until it is approved again."
      submitLabel="Send back" label="What needs to change" why="Say what needs to change"
      send={(note) => hrPost(org, `payroll/runs/${encodeURIComponent(run.id)}/return`, { note })}
    />
  );
}
