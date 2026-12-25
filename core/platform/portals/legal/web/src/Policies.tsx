/**
 * Policies (and consent forms, which are policies of the consent category): their wording, where they are published
 * and whether people must accept them. Every change of wording keeps the old one; when a published policy changes,
 * everyone who accepted it can be told.
 */
import {
  formatDateTime, FormAutocomplete, FormDate, FormDialog, FormNumber, FormSwitch, FormText, LogView, type PortalRecord, useApi, useFormScope, usePortal, useSchemaForm, MoreFields, t,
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
import { AcceptanceForm } from './AcceptanceLog.tsx';
import { api, num, str, type PolicyHistory, type Reach } from './api.ts';
import { Confirm, Empty, Loading, OptionField, Problem, Row, toneOf, useManager, useModule, useOpened } from './common.tsx';
import { noticeSchema, POLICY_TYPES, policySchema, slugify } from './schemas.ts';
import { SigningCard } from './Signing.tsx';
import { FormWording, WordingView } from './wording.tsx';

export function Policies({ title, consent = false }: Readonly<{ title: string; consent?: boolean }>) {
  const module = useModule('policies');
  const [creating, setCreating] = useState(false);
  const { opened, problem, open } = useOpened('policies');
  const close = () => { setCreating(false); open(null); };
  const [recording, setRecording] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);
  const noun = consent ? 'consent form' : 'policy';

  return (
    <Stack spacing={2}>
      <Typography variant="h1">{title}</Typography>
      {consent && (
        <Typography variant="body2" color="text.secondary">
          The wording people agree to when they give consent. Each consent is recorded with the exact wording and the name it was signed with.
        </Typography>
      )}
      {problem && <Problem error={problem} />}
      <LogView
        module={module}
        pinned={consent ? { category: 'consent' } : {}}
        tabs={{ field: 'status', all: 'All' }}
        filters={consent ? [] : ['category']}
        columns={['title', 'policyNo', 'slug', 'category', 'status', 'audience', 'classification', 'effectiveDate', 'requiresAcceptance']}
        tone={toneOf}
        reloadKey={reloadKey}
        onOpen={open}
        empty={consent ? 'No consent forms yet.' : 'No policies yet.'}
        actions={(
          <Stack direction="row" spacing={1}>
            {consent && <Button color="inherit" onClick={() => setRecording(true)}>Record consent</Button>}
            <Button variant="contained" color="inherit" onClick={() => setCreating(true)}>{`New ${noun}`}</Button>
          </Stack>
        )}
      />
      {(creating || opened) && (
        <PolicyForm
          key={opened?.id ?? 'new'}
          policy={opened}
          consent={consent}
          onClose={close}
          onSaved={() => { close(); setReloadKey((k) => k + 1); }}
        />
      )}
      {recording && <AcceptanceForm consent onClose={() => setRecording(false)} onSaved={() => setRecording(false)} />}
    </Stack>
  );
}

/** Whether a new wording is only a small correction, so that nobody is asked to accept it again. */
function SmallFixField({ asks }: Readonly<{ asks: boolean }>) {
  return (
    <FormSwitch
      name="smallFix" label="Only a small correction"
      hint={asks ? 'Whoever accepted the wording before is not asked again. Leave it off when the meaning changed.' : 'The wording stays approved as it was. Leave it off when the meaning changed.'}
    />
  );
}

/** What each choice of who can see a policy means. */
const AUDIENCE: Record<string, string> = {
  public: 'It is on the public pages and in your apps once it is published.',
  staff: 'Only the people who work here see it, in the Employee portal.',
  hr: 'Nobody sees it outside this portal, except who is asked to accept it.',
};

const valuesOf = (p: PortalRecord | null, consent: boolean) => ({
  title: str(p?.values.title),
  slug: str(p?.values.slug),
  category: str(p?.values.category) || (consent ? 'consent' : 'other'),
  policyType: str(p?.values.policyType),
  revision: str(p?.values.revision),
  status: str(p?.values.status) || 'draft',
  requiresAcceptance: p ? p.values.requiresAcceptance !== false : true,
  audience: str(p?.values.audience) || 'public',
  classification: str(p?.values.classification),
  sortOrder: num(p?.values.sortOrder)?.toString() ?? '0',
  effectiveDate: str(p?.values.effectiveDate),
  nextReview: str(p?.values.nextReview),
  owner: str(p?.values.owner),
  ownerEmail: str(p?.values.ownerEmail),
  url: str(p?.values.url),
  content: str(p?.values.content),
  smallFix: false,
  notify: false,
  notifySummary: '',
});

/** Who a change notice would reach, and whether this wording was already announced. */
function NotifyField({ policy }: Readonly<{ policy: PortalRecord }>) {
  const { org } = usePortal();
  const form = useFormScope();
  const reach = useApi<Reach>(api.reach(org.slug, policy.id));
  const count = reach.data?.count ?? 0;
  return (
    <Stack spacing={1} sx={{ p: 1.5, border: 1, borderColor: 'divider', borderRadius: 1 }}>
      <FormSwitch
        name="notify" label="Tell everyone who accepted this policy about the change" disabled={count === 0}
        hint={reach.loading && !reach.data ? 'Counting who accepted it…' : `${count} ${count === 1 ? 'person has' : 'people have'} accepted this policy.`}
      />
      {form.watch('notify') && <FormText name="notifySummary" label="What changed" multiline minRows={2} hint="A short summary for the notice (optional)." />}
    </Stack>
  );
}

export function PolicyForm({ policy, consent, onClose, onSaved }: Readonly<{ policy: PortalRecord | null; consent: boolean; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const [slugTouched, setSlugTouched] = useState(Boolean(policy));
  const [view, setView] = useState<'history' | 'notice' | 'people' | 'delete' | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const isReworded = (content: string) => policy !== null && content !== str(policy.values.content);
  // What people have accepted: the wording of a policy that is published already.
  const rewordsPublished = (content: string) => isReworded(content) && policy?.values.status === 'published';
  const form = useSchemaForm(policySchema, {
    defaultValues: valuesOf(policy, consent),
    onSubmit: async (values) => {
      const smallFix = values.smallFix && rewordsPublished(values.content);
      const body = { ...values, smallFix, notify: values.notify && !smallFix && isReworded(values.content), version: policy?.version };
      if (policy) await api.editPolicy(org.slug, policy.id, body);
      else await api.createPolicy(org.slug, body);
      onSaved();
    },
  });
  const noun = consent ? 'consent form' : 'policy';

  return (
    <>
    <FormDialog
      title={policy ? `Edit ${noun}` : `New ${noun}`}
      description={policy ? `${str(policy.values.policyNo)} · last edited by ${str(policy.values.editedBy) || policy.updatedBy}` : undefined}
      submitLabel={policy ? 'Save' : `Create ${noun}`}
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      {policy && (
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <Button size="small" color="inherit" onClick={() => setView('history')}>Version history ({(num(policy.values.versionCount) ?? 0) + 1})</Button>
          {manager && policy.values.status === 'published' && <Button size="small" color="inherit" onClick={() => setView('notice')}>Send change notice</Button>}
          <Button color="inherit" onClick={() => setView('people')}>Asked to accept</Button>
          <Button color="inherit" component="a" href={api.pdf(org.slug, 'policies', policy.id)}>PDF</Button>
          <Button color="inherit" component="a" href={api.word(org.slug, 'policies', policy.id)}>Word</Button>
          {manager && <Button color="error" onClick={() => setView('delete')}>Delete</Button>}
        </Stack>
      )}
      {policy && str(policy.values.approvedBy) && (
        <Typography variant="body2" color="text.secondary">Approved by {str(policy.values.approvedBy)} on {formatDateTime(str(policy.values.approvedAt))}</Typography>
      )}
      {done && <Alert severity="success">{done}</Alert>}
      <FormText name="title" label="Title" onChange={(title) => { if (!slugTouched) form.setValue('slug', slugify(title)); }} />
      <Row>
        <FormText name="slug" label="Slug" hint="The address of the policy: lowercase words joined by hyphens." onChange={() => setSlugTouched(true)} />
        {!consent && <OptionField module="policies" field="category" />}
      </Row>
      <OptionField module="policies" field="status" />
      <FormSwitch name="requiresAcceptance" label="People must accept it" />
      <FormWording name="content" label={consent ? 'Consent text' : 'Content'} />
      {manager && rewordsPublished(form.watch('content')) && <SmallFixField asks={form.watch('requiresAcceptance')} />}
      {policy && isReworded(form.watch('content')) && manager && form.watch('status') === 'published' && !form.watch('smallFix') && <NotifyField policy={policy} />}
      <MoreFields title={t('Classification')}>
        <Stack spacing={2}>
          <Row>
            <FormAutocomplete name="policyType" label="Type" freeSolo options={POLICY_TYPES.map((value) => ({ value, label: value }))} />
            <FormText name="revision" label="Revision" />
          </Row>
          <Row>
            <OptionField module="policies" field="audience" />
            <OptionField module="policies" field="classification" />
          </Row>
          <Typography variant="body2" color="text.secondary">{AUDIENCE[str(form.watch('audience'))]}</Typography>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Dates and owner')}>
        <Stack spacing={2}>
          <Row>
            <FormDate name="effectiveDate" label="Effective date" />
            <FormDate name="nextReview" label="Next review" />
            <FormNumber name="sortOrder" label="Order" />
          </Row>
          <Row>
            <FormText name="owner" label="Owner" />
            <FormText name="ownerEmail" label="Owner's email" type="email" hint="They are told, with the alert addresses, two weeks before the next review and once it is late." />
          </Row>
          <FormText name="url" label="Published at (link)" />
        </Stack>
      </MoreFields>
    </FormDialog>
      {view === 'people' && policy && (
        <Dialog open onClose={() => setView(null)} fullWidth maxWidth="md" aria-labelledby="people-title">
          <DialogTitle id="people-title">{str(policy.values.title)}</DialogTitle>
          <DialogContent dividers><SigningCard module="policies" record={policy} onChanged={() => {}} /></DialogContent>
          <DialogActions><Button color="inherit" onClick={() => setView(null)}>Close</Button></DialogActions>
        </Dialog>
      )}
      {view === 'delete' && policy && (
        <Confirm
          title={`Delete ${noun}?`} confirmLabel="Delete" danger onClose={() => setView(null)}
          onConfirm={async () => {
            await api.remove(org.slug, 'policies', policy);
            onSaved();
          }}
        >
          “{str(policy.values.title)}” is taken down and nobody can accept it any more. Who accepted it stays on record.
        </Confirm>
      )}
      {view === 'history' && policy && <VersionsDialog policy={policy} onClose={() => setView(null)} />}
      {view === 'notice' && policy && (
        <NoticeDialog policy={policy} onClose={() => setView(null)} onSent={(n) => { setView(null); setDone(`Change notice queued for ${n} ${n === 1 ? 'person' : 'people'}.`); }} />
      )}
    </>
  );
}

/** Every wording the policy has had, newest first. */
export function VersionsDialog({ policy, onClose }: Readonly<{ policy: PortalRecord; onClose: () => void }>) {
  const { org } = usePortal();
  const history = useApi<PolicyHistory>(api.policyVersions(org.slug, policy.id));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="versions-title">
      <DialogTitle id="versions-title">Versions of “{str(policy.values.title)}”</DialogTitle>
      <DialogContent dividers>
        {history.loading && !history.data && <Loading />}
        {history.error && <Problem error={history.error} retry={history.reload} />}
        {history.data?.items.length === 0 && <Empty>No versions yet.</Empty>}
        {history.data?.items.map((w) => (
          <Box key={w.id + w.versionNo} sx={{ py: 1.5, borderTop: 1, borderColor: 'divider' }}>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>
              Version {w.versionNo}{w.isCurrent ? ' (current)' : ''} · {formatDateTime(w.createdAt)} · {w.editedBy || 'unknown author'}{w.approvedBy && ` · approved by ${w.approvedBy}`}
            </Typography>
            <Typography variant="caption" color="text.secondary" sx={{ fontFamily: 'monospace' }}>{w.contentHash.slice(0, 12)}</Typography>
            <Box tabIndex={0} role="group" aria-label={`Version ${w.versionNo}`} sx={{ maxHeight: 200, overflow: 'auto' }}><WordingView content={w.content} empty="—" /></Box>
          </Box>
        ))}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

/** Tell everyone who accepted the policy about its current wording. */
export function NoticeDialog({ policy, onClose, onSent }: Readonly<{ policy: PortalRecord; onClose: () => void; onSent: (n: number) => void }>) {
  const { org } = usePortal();
  const reach = useApi<Reach>(api.reach(org.slug, policy.id));
  const form = useSchemaForm(noticeSchema, { defaultValues: { summary: '' }, onSubmit: async ({ summary }) => onSent((await api.notify(org.slug, policy.id, summary)).notified) });
  const count = reach.data?.count ?? 0;
  return (
    <FormDialog title="Send change notice?" submitLabel="Send notice" busyLabel="Working…" maxWidth="xs" onClose={onClose} form={form}>
      <Typography variant="body2">
        {reach.data?.alreadyNotified
          ? 'Everyone who accepted this policy has already been told about this wording.'
          : `A notice about “${str(policy.values.title)}” goes to the ${count} ${count === 1 ? 'person' : 'people'} who accepted it.`}
      </Typography>
      <FormText name="summary" label="What changed" multiline minRows={2} />
    </FormDialog>
  );
}

export function Consents({ title }: Readonly<{ title: string }>) {
  return <Policies title={title} consent />;
}
