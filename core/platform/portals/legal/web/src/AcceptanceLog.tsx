/**
 * The acceptance log: who accepted which policy, in which wording (its fingerprint), how and where. One entry shows
 * the wording that was accepted against every wording since, the person's other acceptances and what they still
 * have to accept.
 */
import {
  Card, formatDateTime, FormDialog, FormSelect, FormText, KeyValues, listQuery, LogView, moduleApi, type PortalRecord, type RecordPage, StatusChip, useApi, usePortal, useSchemaForm, withQuery, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, str, type AcceptanceDetail } from './api.ts';
import { Empty, Loading, OptionField, Problem, useLabel, useModule } from './common.tsx';
import { acceptanceSchema } from './schemas.ts';
import { WordingView } from './wording.tsx';

export function AcceptanceLog({ title }: Readonly<{ title: string }>) {
  const module = useModule('acceptances');
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [recording, setRecording] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);
  return (
    <Stack spacing={2}>
      <Typography variant="h1">{title}</Typography>
      <LogView
        module={module}
        tabs={{ field: 'method', all: 'All' }}
        filters={['surface']}
        columns={['email', 'name', 'policy', 'method', 'surface', 'acceptedAt']}
        reloadKey={reloadKey}
        onOpen={setOpen}
        empty="Nobody has accepted a policy yet."
        actions={<Button variant="contained" color="inherit" onClick={() => setRecording(true)}>Record acceptance</Button>}
      />
      {recording && <AcceptanceForm onClose={() => setRecording(false)} onSaved={() => { setRecording(false); setReloadKey((k) => k + 1); }} />}
      {open && <AcceptanceDetailDialog acceptance={open} onClose={() => setOpen(null)} />}
    </Stack>
  );
}

/** Someone accepted policies outside the product (on paper, by email): recorded against each one's current wording. */
export function AcceptanceForm({ consent = false, onClose, onSaved }: Readonly<{ consent?: boolean; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const filters: Record<string, string> = consent ? { status: 'published', category: 'consent' } : { status: 'published' };
  const published = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'policies'), listQuery({ filters, pageSize: 100 })));
  const form = useSchemaForm(acceptanceSchema, {
    defaultValues: { email: '', name: '', policyIds: [], method: consent ? 'consent' : 'manual', surface: 'portal', signedName: '', organization: '' },
    onSubmit: async (values) => {
      await api.accept(org.slug, values);
      onSaved();
    },
  });
  const options = published.data?.items ?? [];

  return (
    <FormDialog
      title={consent ? 'Record consent' : 'Record acceptance'}
      description="Recorded against the wording each policy has now."
      submitLabel="Record"
      onClose={onClose}
      form={form}
    >
      <FormText name="email" label="Email" />
      <FormText name="name" label="Name" />
      {published.error && <Problem error={published.error} retry={published.reload} />}
      <FormSelect
        name="policyIds" label={consent ? 'Consent forms' : 'Policies'} slotProps={{ select: { multiple: true } }}
        options={options.map((p) => ({ value: p.id, label: str(p.values.title) }))} hint={published.data && options.length === 0 ? 'Nothing is published yet.' : undefined}
      />
      {!consent && <OptionField module="acceptances" field="method" />}
      {form.watch('method') === 'consent' && <FormText name="signedName" label="Signed as" hint="The name the consent was signed with." />}
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <OptionField module="acceptances" field="surface" />
          <FormText name="organization" label="Organization" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

export function AcceptanceDetailDialog({ acceptance, onClose }: Readonly<{ acceptance: PortalRecord; onClose: () => void }>) {
  const { org } = usePortal();
  const detail = useApi<AcceptanceDetail>(api.acceptanceDetail(org.slug, acceptance.id));
  const method = useLabel('acceptances', 'method');
  const surface = useLabel('acceptances', 'surface');
  const d = detail.data;
  const a = d?.acceptance ?? acceptance;

  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="acceptance-title">
      <DialogTitle id="acceptance-title">{str(a.values.email)} · {str(a.values.policyTitle) || 'Policy'}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={2}>
          <KeyValues
            items={[
              ['Accepted', formatDateTime(str(a.values.acceptedAt))],
              ['Name', str(a.values.name) || '—'],
              ['How', method(a.values.method) || '—'],
              ['Where', surface(a.values.surface) || '—'],
              ['Signed as', str(a.values.signedName) || '—'],
              ['Organization', str(a.values.organization) || '—'],
              ['Policy number', str(a.values.policyNo) || '—'],
              ['Wording fingerprint', <Box key="h" component="span" sx={{ fontFamily: 'monospace', fontSize: '0.8125rem' }}>{str(a.values.contentHash).slice(0, 16) || '—'}</Box>],
            ]}
          />
          {detail.loading && !d && <Loading />}
          {detail.error && <Problem error={detail.error} retry={detail.reload} />}
          {str(a.values.accountDeletedAt) && <Alert severity="info">This person deleted their account on {formatDateTime(str(a.values.accountDeletedAt))}. What they accepted is kept as evidence.</Alert>}
          {d && !d.policy && <Alert severity="warning">This policy has been deleted.</Alert>}
          {d?.policy && (
            d.acceptedVersion
              ? d.isCurrent
                ? <Alert severity="success">Accepted the current wording (version {d.acceptedVersion.versionNo}).</Alert>
                : d.stillCounts
                  ? <Alert severity="success">Accepted version {d.acceptedVersion.versionNo}. It still counts: only small corrections followed.</Alert>
                  : <Alert severity="warning">Accepted version {d.acceptedVersion.versionNo}; the policy has changed since.</Alert>
              : <Alert severity="warning">The wording that was accepted is no longer kept.</Alert>
          )}
          {d?.acceptedVersion && (
            <Card title={`Accepted wording (version ${d.acceptedVersion.versionNo})`}>
              <Box tabIndex={0} role="group" aria-label="Wording accepted" sx={{ maxHeight: 220, overflow: 'auto' }}><WordingView content={d.acceptedVersion.content} empty="—" /></Box>
            </Card>
          )}
          {d && d.policyHistory.length > 0 && (
            <Card title="Policy history">
              {[...d.policyHistory].reverse().map((w) => (
                <Typography key={w.id + w.versionNo} variant="body2">
                  Version {w.versionNo}{w.isCurrent ? ' (current)' : ''} · {formatDateTime(w.createdAt)} · {w.editedBy || '—'}
                  {w.contentHash === str(a.values.contentHash) ? ' · accepted' : ''}
                </Typography>
              ))}
            </Card>
          )}
          {d && (
            <Card title="Still to accept">
              {d.outstanding.length === 0
                ? <Empty>Nothing: every published policy is accepted in its current wording.</Empty>
                : d.outstanding.map((p) => <Typography key={p.id} variant="body2">{str(p.values.title)}</Typography>)}
            </Card>
          )}
          {d && (
            <Card title={`Others who accepted this wording (${d.sameWordingCount})`}>
              {d.sameWording.length === 0
                ? <Empty>Nobody else has accepted this wording.</Empty>
                : d.sameWording.map((p) => (
                  <Typography key={p.id} variant="body2" sx={{ overflowWrap: 'anywhere' }}>{[str(p.values.name), str(p.values.email), formatDateTime(str(p.values.acceptedAt))].filter(Boolean).join(' · ')}</Typography>
                ))}
              {d.sameWordingCount > d.sameWording.length && <Typography variant="caption" color="text.secondary">The latest {d.sameWording.length} are shown.</Typography>}
            </Card>
          )}
          {d && (
            <Card title={`Everything ${str(a.values.email)} accepted`}>
              {d.personAcceptances.map((p) => (
                <Stack key={p.id} direction="row" spacing={1} sx={{ alignItems: 'center', py: 0.5 }}>
                  <Typography variant="body2" sx={{ flexGrow: 1 }}>{str(p.values.policyTitle) || 'Policy'}</Typography>
                  <StatusChip label={method(p.values.method)} />
                  <Typography variant="caption" color="text.secondary">{formatDateTime(str(p.values.acceptedAt))}</Typography>
                </Stack>
              ))}
            </Card>
          )}
        </Stack>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
