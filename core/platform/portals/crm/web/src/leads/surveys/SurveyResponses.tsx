/** What came in through a survey's open link: a list by state and email address, each response in full, erasing one. */
import { errorMessage, notifyError, notifySuccess, ScrollBox, sectionPath, StatusChip, useApi, useConfirm, useDebounced, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TablePagination from '@mui/material/TablePagination';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { Empty, Loading, Problem } from '../../common.tsx';
import type { Survey } from '../detail/tabsApi.ts';
import { answerText, deleteSurveyResponse, deviceLabel, sourceLabel, STATE_LABEL, surveyResponsesPath, timeText, type SurveyResponse, type SurveyResponses } from './openApi.ts';

const when = (iso: string | null) => (iso ? new Date(iso).toLocaleString() : '—');
const TONE = { done: 'good', waiting: 'warn', started: 'neutral' } as const;
const who = (r: SurveyResponse) => (r.email ? `${r.email}${r.verified ? '' : ' (not proven)'}` : 'No name');

function Fact({ label, value }: Readonly<{ label: string; value: string }>) {
  return <Typography variant="body2"><Typography component="span" variant="body2" color="text.secondary">{label}: </Typography>{value}</Typography>;
}

function ResponseDialog({ r, survey, manager, onClose, onGone }: Readonly<{ r: SurveyResponse; survey: Survey; manager: boolean; onClose: () => void; onGone: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const erase = async () => {
    if (!(await confirm({ title: 'Delete this response?', message: 'It is erased for good, on its lead too, and no longer counts in the numbers.', confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await deleteSurveyResponse(org.slug, r.id);
      notifySuccess('Response deleted.');
      onGone();
    } catch (e) { notifyError(errorMessage(e)); }
  };
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="survey-response">
      <DialogTitle id="survey-response">{who(r)}</DialogTitle>
      <DialogContent>
        <Stack spacing={2}>
          <Stack spacing={0.5}>
            <Fact label="State" value={STATE_LABEL[r.state]} />
            <Fact label="Began" value={when(r.startedAt)} />
            <Fact label="Sent" value={when(r.submittedAt)} />
            <Fact label="Time" value={timeText(r.seconds)} />
            <Fact label="Came from" value={sourceLabel(r.source)} />
            <Fact label="Device" value={deviceLabel(r.device)} />
            {r.stoppedAfter && <Fact label="Stopped after" value={r.stoppedAfter} />}
            {r.lead && <Typography variant="body2"><Link component={RouterLink} to={`${sectionPath(org.slug, 'leads')}/${r.lead}`}>{r.leadName || 'The lead'}</Link></Typography>}
          </Stack>
          {survey.questions.filter((q) => q.type !== 'SECTION').map((q) => (
            <div key={q.qid}>
              <Typography variant="subtitle2">{q.label}</Typography>
              <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{answerText(r.answers[q.qid]) || 'No answer'}</Typography>
            </div>
          ))}
        </Stack>
      </DialogContent>
      <DialogActions>
        {manager && <Button color="error" onClick={() => void erase()}>Delete</Button>}
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
    </Dialog>
  );
}

export function SurveyResponsesTab({ survey }: Readonly<{ survey: Survey }>) {
  const { org, session } = usePortal();
  const manager = session.user.admin || org.role === 'owner' || org.role === 'admin';
  const [state, setState] = useState('');
  const [typed, setTyped] = useState('');
  const email = useDebounced(typed);
  const [page, setPage] = useState(0);
  const [open, setOpen] = useState<SurveyResponse | null>(null);
  const list = useApi<SurveyResponses>(surveyResponsesPath(org.slug, survey.id, { state, email, page: page + 1 }));
  const d = list.data;
  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <TextField select size="small" label="State" value={state} onChange={(e) => { setState(e.target.value); setPage(0); }} sx={{ minWidth: 200 }}>
          <MenuItem value="">Every state</MenuItem>
          {Object.entries(STATE_LABEL).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
        <TextField size="small" type="search" label="Search email addresses" value={typed} onChange={(e) => { setTyped(e.target.value); setPage(0); }} sx={{ minWidth: 260 }} />
      </Stack>
      {list.error && !d && <Problem error={list.error} retry={list.reload} />}
      {list.loading && !d && <Loading />}
      {d && d.total === 0 && <Empty>{state || email ? 'No response fits. Change the state or the search.' : 'No responses yet. They show here as soon as somebody starts to answer.'}</Empty>}
      {d && d.total > 0 && (
        <>
          <ScrollBox label="Responses">
            <Table size="small" aria-label="Responses">
              <TableHead>
                <TableRow><TableCell>Who</TableCell><TableCell>State</TableCell><TableCell>Began</TableCell><TableCell>Came from</TableCell><TableCell>Lead</TableCell><TableCell align="right">Time</TableCell><TableCell /></TableRow>
              </TableHead>
              <TableBody>
                {d.items.map((r) => (
                  <TableRow key={r.id}>
                    <TableCell>{who(r)}</TableCell>
                    <TableCell><StatusChip label={STATE_LABEL[r.state]} tone={TONE[r.state]} /></TableCell>
                    <TableCell>{when(r.startedAt)}</TableCell><TableCell>{sourceLabel(r.source)}</TableCell><TableCell>{r.leadName ?? '—'}</TableCell>
                    <TableCell align="right">{timeText(r.seconds)}</TableCell>
                    <TableCell align="right"><Button color="inherit" onClick={() => setOpen(r)} aria-label={`Open the response of ${who(r)}`}>Open</Button></TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
          <TablePagination component="div" count={d.total} page={page} rowsPerPage={d.pageSize} rowsPerPageOptions={[d.pageSize]} onPageChange={(_, p) => setPage(p)} />
        </>
      )}
      {open && <ResponseDialog r={open} survey={survey} manager={manager} onClose={() => setOpen(null)} onGone={() => { setOpen(null); list.reload(); }} />}
    </Stack>
  );
}
