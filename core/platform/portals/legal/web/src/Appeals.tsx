/**
 * Appeals: someone contests an action taken on their account (points taken away, a penalty, a suspension). An
 * appeal is logged with what happened and why it is contested, then accepted or denied once by an owner or admin;
 * a denial always says why.
 */
import {
  formatDate, formatDateTime, FormDate, FormDialog, FormNumber, FormRadio, FormText, KeyValues, LogView, type PortalRecord, StatusChip, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, num, str } from './api.ts';
import { OptionField, Row, toneOf, useLabel, useManager, useModule } from './common.tsx';
import { appealSchema, decisionSchema } from './schemas.ts';

export function Appeals({ title }: Readonly<{ title: string }>) {
  const module = useModule('appeals');
  const [logging, setLogging] = useState(false);
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const refresh = () => setReloadKey((k) => k + 1);
  return (
    <Stack spacing={2}>
      <Typography variant="h1">{title}</Typography>
      <LogView
        module={module}
        tabs={{ field: 'status', all: 'All appeals' }}
        filters={['action', 'accountType']}
        columns={['subject', 'appealNo', 'appellantEmail', 'action', 'points', 'reason', 'status']}
        tone={toneOf}
        reloadKey={reloadKey}
        onOpen={setOpen}
        empty="No appeals yet."
        actions={<Button variant="contained" color="inherit" onClick={() => setLogging(true)}>Log appeal</Button>}
      />
      {logging && <AppealForm onClose={() => setLogging(false)} onSaved={() => { setLogging(false); refresh(); }} />}
      {open && <AppealDetail key={open.id} appeal={open} onClose={() => setOpen(null)} onChanged={(a) => { refresh(); setOpen(a); }} />}
    </Stack>
  );
}

/** How much more fits in a text of at most 1000 characters. */
const left = (text: string) => `${1000 - text.trim().length} characters left`;

export function AppealForm({ onClose, onSaved }: Readonly<{ onClose: () => void; onSaved: (a: PortalRecord) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(appealSchema, {
    defaultValues: {
      subject: '', account: '', accountType: 'customer', appellantName: '', appellantEmail: '', action: 'deduction', points: '', remark: '', actionDate: '', reason: '', message: '',
    },
    // Points are stored as what was taken away: a negative number.
    onSubmit: async (v) => onSaved(await api.createAppeal(org.slug, { ...v, points: v.points && -v.points, actionDate: v.actionDate || null })),
  });
  return (
    <FormDialog
      title="Log appeal"
      submitLabel="Log appeal"
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      <FormText name="subject" label="What is being appealed" />
      <Row>
        <FormText name="appellantName" label="Name" />
        <FormText name="appellantEmail" label="Email" />
      </Row>
      <OptionField module="appeals" field="reason" />
      <FormText name="message" label="Why it should be reversed" multiline minRows={3} hint={left(form.watch('message'))} />
      <MoreFields title={t('Account details')}>
        <Stack spacing={2}>
          <Row>
            <FormText name="account" label="Account" />
            <OptionField module="appeals" field="accountType" />
          </Row>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Action taken')}>
        <Stack spacing={2}>
          <Row>
            <OptionField module="appeals" field="action" label="Action taken" />
            <FormNumber name="points" label="Points taken away" />
            <FormDate name="actionDate" label="Date of the action" />
          </Row>
          <FormText name="remark" label="Remark given with the action" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

export function AppealDetail({ appeal, onClose, onChanged }: Readonly<{ appeal: PortalRecord; onClose: () => void; onChanged: (a: PortalRecord) => void }>) {
  const manager = useManager();
  const [a, setA] = useState(appeal);
  const [deciding, setDeciding] = useState(false);
  const status = useLabel('appeals', 'status');
  const action = useLabel('appeals', 'action');
  const reason = useLabel('appeals', 'reason');
  const accountType = useLabel('appeals', 'accountType');
  const pending = a.values.status === 'pending';
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="appeal-title">
      <DialogTitle id="appeal-title">{str(a.values.subject)}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={2}>
          <StatusChip label={status(a.values.status)} tone={toneOf('status', str(a.values.status))} />
          <KeyValues
            items={[
              ['Appeal', str(a.values.appealNo) || '—'],
              ['Filed', formatDateTime(a.createdAt)],
              ['Appellant', [str(a.values.appellantName), str(a.values.appellantEmail)].filter(Boolean).join(' · ')],
              ['Account', [str(a.values.account), accountType(a.values.accountType)].filter(Boolean).join(' · ') || '—'],
              ['Action taken', action(a.values.action) || '—'],
              ['Points', num(a.values.points)?.toString() ?? '—'],
              ['Date of the action', str(a.values.actionDate) ? formatDate(str(a.values.actionDate)) : '—'],
              ['Remark', str(a.values.remark) || '—'],
              ['Reason', reason(a.values.reason) || '—'],
            ]}
          />
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{str(a.values.message)}</Typography>
          {!pending && (
            <Alert severity={a.values.status === 'accepted' ? 'success' : 'warning'}>
              {status(a.values.status)} by {str(a.values.decidedBy) || 'someone'}{a.values.decidedAt ? ` on ${formatDateTime(str(a.values.decidedAt))}` : ''}
              {str(a.values.decisionNote) ? `: ${str(a.values.decisionNote)}` : '.'}
            </Alert>
          )}
          {pending && !manager && <Typography variant="caption" color="text.secondary">Only owners and admins decide appeals.</Typography>}
        </Stack>
      </DialogContent>
      <DialogActions>
        {pending && manager && <Button variant="contained" color="inherit" onClick={() => setDeciding(true)}>Decide</Button>}
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
      {deciding && <DecisionDialog appeal={a} onClose={() => setDeciding(false)} onDecided={(next) => { setA(next); setDeciding(false); onChanged(next); }} />}
    </Dialog>
  );
}

export function DecisionDialog({ appeal, onClose, onDecided }: Readonly<{ appeal: PortalRecord; onClose: () => void; onDecided: (a: PortalRecord) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(decisionSchema, {
    defaultValues: { decision: 'accept', note: '' },
    onSubmit: async ({ decision, note }) => onDecided(await api.decide(org.slug, appeal.id, decision, note)),
  });
  const denied = form.watch('decision') === 'deny';
  return (
    <FormDialog
      title="Decide appeal"
      description="The decision is final: an appeal is decided once."
      submitLabel={denied ? 'Deny appeal' : 'Accept appeal'}
      onClose={onClose}
      form={form}
    >
      <FormRadio name="decision" label="Decision" row options={[{ value: 'accept', label: 'Accept' }, { value: 'deny', label: 'Deny' }]} />
      <FormText name="note" label={denied ? 'Why it is denied' : 'Note (optional)'} multiline minRows={3} hint={left(form.watch('note'))} />
    </FormDialog>
  );
}
