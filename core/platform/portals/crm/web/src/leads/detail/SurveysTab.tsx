/**
 * The lead page's Survey tab: pick the survey (the lead's type and category pick one first),
 * "Fill manually" (the stepper in a dialog), "Generate link" (a one-use public link, copied to the clipboard and
 * shown once), and every generation in a table: source (Manual, Link, App), status, generated and submitted times.
 * A row opens its answers to fill or edit; a pending link can be revoked; an entry can be deleted (confirmed).
 */
import { Empty, errorMessage, formatDateTime, Loading, notifyError, notifySuccess, OpenRow, Problem, ScrollBox, StatusChip, SurveyStepper, useApi, useConfirm, usePortal, type SurveyAnswers, type SurveySection, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import {
  createSurveyLink, deleteSurveyEntry, leadSurveysPath, revokeSurveyLink, saveSurveyResponse,
  type LeadSurveys, type Survey, type SurveyEntry,
} from './tabsApi.ts';

const SOURCE: Record<SurveyEntry['source'], string> = { MANUAL: 'Manual', LINK: 'Link', APP: 'App', OPEN: 'Open link' };
const STATUS: Record<SurveyEntry['status'], { label: string; tone: Tone }> = {
  pending: { label: 'Waiting for answers', tone: 'info' },
  filled: { label: 'Filled', tone: 'good' },
  revoked: { label: 'Revoked', tone: 'neutral' },
};

export const toSections = (s: Survey): SurveySection[] =>
  s.sections.map((x) => ({ key: x.key, title: x.title, questions: x.questions.map((q) => ({ key: q.key, label: q.label, kind: q.kind, required: q.required, options: q.options, hint: q.hint ?? undefined })) }));

async function copy(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

function FillDialog({ survey, entry, onClose, onSave }: Readonly<{ survey: Survey; entry: SurveyEntry | null; onClose: () => void; onSave: (answers: SurveyAnswers) => Promise<void> }>) {
  const [answers, setAnswers] = useState<SurveyAnswers>(entry?.answers ?? {});
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <Dialog open onClose={busy ? undefined : onClose} fullWidth maxWidth="md" aria-labelledby="fill-title">
      <DialogTitle id="fill-title">{survey.title}</DialogTitle>
      <DialogContent dividers>
        {survey.description && <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>{survey.description}</Typography>}
        <SurveyStepper
          sections={toSections(survey)}
          answers={answers}
          onChange={setAnswers}
          disabled={busy}
          submitLabel="Save answers"
          onSubmit={async (a) => {
            setBusy(true);
            setProblem(null);
            try { await onSave(a); } catch (e) { setProblem(errorMessage(e)); } finally { setBusy(false); }
          }}
        />
        {problem && <Alert severity="error" sx={{ mt: 2 }}>{problem}</Alert>}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose} disabled={busy}>Cancel</Button></DialogActions>
    </Dialog>
  );
}

export function SurveysTab({ leadId }: Readonly<{ leadId: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const data = useApi<LeadSurveys>(leadSurveysPath(org.slug, leadId));
  const [picked, setPicked] = useState('');
  const [filling, setFilling] = useState<{ survey: Survey; entry: SurveyEntry | null } | null>(null);
  const [link, setLink] = useState<{ url: string; copied: boolean } | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!picked && data.data) setPicked(data.data.suggested ?? data.data.surveys[0]?.id ?? '');
  }, [data.data, picked]);

  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const { surveys, entries } = data.data!;
  const survey = surveys.find((s) => s.id === picked) ?? null;

  const generate = async () => {
    setBusy(true);
    try {
      const r = await createSurveyLink(org.slug, leadId, survey!.id);
      const copied = await copy(r.url);
      setLink({ url: r.url, copied });
      notifySuccess(copied ? 'Link copied to the clipboard.' : 'Link generated.');
      data.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const revoke = async (e: SurveyEntry) => {
    if (!(await confirm({ title: 'Revoke this link?', message: 'The link stops working. The entry stays in the log.', confirmLabel: 'Revoke', destructive: true }))) return;
    try { await revokeSurveyLink(org.slug, e.id); notifySuccess('Link revoked.'); data.reload(); } catch (x) { notifyError(errorMessage(x)); }
  };
  const remove = async (e: SurveyEntry) => {
    if (!(await confirm({ title: 'Delete survey entry?', message: 'This permanently removes this generation/response from the log.', confirmLabel: 'Delete', destructive: true }))) return;
    try { await deleteSurveyEntry(org.slug, e.id); notifySuccess('Survey entry deleted.'); data.reload(); } catch (x) { notifyError(errorMessage(x)); }
  };
  const openEntry = (e: SurveyEntry) => {
    const s = surveys.find((x) => x.id === e.survey);
    if (!s) { notifyError('This survey is no longer active.'); return; }
    setFilling({ survey: s, entry: e });
  };

  return (
    <Stack spacing={2}>
      <Typography variant="body2" color="text.secondary">Fill it as a stepper, share a public link, or click a row to fill/edit — every generation is logged.</Typography>
      {surveys.length === 0 ? (
        <Empty>No surveys fit this lead yet. Add one in Settings › Lead surveys.</Empty>
      ) : (
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5} sx={{ alignItems: { sm: 'center' } }}>
          <TextField select size="small" label="Survey" value={picked} onChange={(e) => setPicked(e.target.value)} sx={{ minWidth: 260 }}>
            {surveys.map((s) => <MenuItem key={s.id} value={s.id}>{s.title}{s.category ? ` · ${s.category}` : ''}{s.subCategory ? ` / ${s.subCategory}` : ''}</MenuItem>)}
          </TextField>
          <Button variant="contained" color="inherit" disabled={!survey || busy} onClick={() => survey && setFilling({ survey, entry: null })}>Fill manually</Button>
          <Button variant="outlined" color="inherit" disabled={!survey || busy} onClick={() => void generate()}>Generate link</Button>
        </Stack>
      )}
      {entries.length === 0 ? (
        <Empty>No surveys generated yet. Click “Fill manually” or “Generate link”.</Empty>
      ) : (
        <ScrollBox label="Survey entries">
          <Table size="small" aria-label="Survey entries">
            <TableHead>
              <TableRow>
                <TableCell>Survey</TableCell>
                <TableCell>Source</TableCell>
                <TableCell>Status</TableCell>
                <TableCell>Generated</TableCell>
                <TableCell>Submitted</TableCell>
                <TableCell align="right">Actions</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {entries.map((e) => (
                <OpenRow key={e.id} onOpen={e.status === 'revoked' ? undefined : () => openEntry(e)}>
                  <TableCell>{e.surveyTitle}</TableCell>
                  <TableCell>{SOURCE[e.source]}</TableCell>
                  <TableCell><StatusChip label={STATUS[e.status].label} tone={STATUS[e.status].tone} /></TableCell>
                  <TableCell>{e.generatedAt ? formatDateTime(e.generatedAt) : '—'}{e.generatedBy ? ` · ${e.generatedBy}` : ''}</TableCell>
                  <TableCell>{e.submittedAt ? formatDateTime(e.submittedAt) : '—'}</TableCell>
                  <TableCell align="right" onClick={(x) => x.stopPropagation()}>
                    {e.source === 'LINK' && e.status === 'pending' && <Button size="small" color="inherit" onClick={() => void revoke(e)}>Revoke</Button>}
                    <Button size="small" color="error" onClick={() => void remove(e)}>Delete</Button>
                  </TableCell>
                </OpenRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      {filling && (
        <FillDialog
          survey={filling.survey}
          entry={filling.entry}
          onClose={() => setFilling(null)}
          onSave={async (answers) => {
            await saveSurveyResponse(org.slug, leadId, filling.survey.id, answers, filling.entry?.id);
            notifySuccess('Answers saved.');
            setFilling(null);
            data.reload();
          }}
        />
      )}
      {link && (
        <Dialog open onClose={() => setLink(null)} fullWidth maxWidth="sm" aria-labelledby="link-title">
          <DialogTitle id="link-title">Survey link</DialogTitle>
          <DialogContent dividers>
            <Stack spacing={1.5}>
              <Typography variant="body2" color="text.secondary">Share this link with the lead. It works for one submission and is shown only now.</Typography>
              <TextField size="small" label="Link" value={link.url} slotProps={{ htmlInput: { readOnly: true } }} fullWidth />
              {link.copied && <Alert severity="success">Copied to the clipboard.</Alert>}
            </Stack>
          </DialogContent>
          <DialogActions>
            <Button color="inherit" onClick={() => void copy(link.url).then((ok) => { setLink({ ...link, copied: ok }); if (!ok) notifyError('Copy the link by hand.'); })}>Copy link</Button>
            <Button color="inherit" onClick={() => setLink(null)}>Done</Button>
          </DialogActions>
        </Dialog>
      )}
    </Stack>
  );
}
