/**
 * DNS records changed at the provider itself, through the DNS connection of Integrations: look at the records there,
 * add, change or delete one after a preview and a confirmation, see who changed what, and move a domain's records to
 * another provider (Cloudflare, say). Tech keeps no key; every change is written down with its reason.
 */
import { Card, FormCheckbox, FormDialog, FormNumber, FormSelect, FormText, notifySuccess, notifyWarning, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import {
  applyDnsChange, applyDnsMove, dnsHistoryPath, managedDnsPath, planDnsMove, previewDnsChange, providerRecordsPath,
  type DnsChange, type DnsHistoryLine, type DnsMoveInput, type DnsMovePlan, type DnsPreview, type ManagedDomains, type ProviderRecord, type ProviderRecords, type RecordDraft,
} from './api.ts';
import { Loading, message, Problem, Rows } from './common.tsx';
import { DNS_TYPES, dnsConfirmSchema, dnsMoveSchema, dnsRecordSchema } from './schemas.ts';

const TYPES = DNS_TYPES.map((t) => ({ value: t, label: t }));

export function DnsManage() {
  const { org } = usePortal();
  const domains = useApi<ManagedDomains>(managedDnsPath(org.slug));
  const [domain, setDomain] = useState('');
  if (domains.error && !domains.data) return <Problem error={domains.error} retry={domains.reload} />;
  if (!domains.data) return <Loading />;
  const { connected, message: said, domains: all } = domains.data;
  const usable = all.filter((d) => d.reachable && d.allowed);
  return (
    <Card title="Records at your DNS provider">
      {!connected && <Alert severity="warning">{said} Connect your DNS provider in Integrations, then come back.</Alert>}
      {connected && usable.length === 0 && <Alert severity="info">No domain on your list is at the connected provider. Add the domain to your list of domains, or check the connection in Integrations.</Alert>}
      {usable.length > 0 && (
        <TextField select label="Domain" value={domain} onChange={(e) => setDomain(e.target.value)} helperText="Only domains of your own that the connected provider reaches." sx={{ maxWidth: 360 }}>
          {usable.map((d) => <MenuItem key={d.id} value={d.id}>{d.domain}</MenuItem>)}
        </TextField>
      )}
      {domain && <Provider key={domain} domain={domain} name={usable.find((d) => d.id === domain)!.domain} />}
    </Card>
  );
}

type Work = { kind: 'save' | 'delete'; change: DnsChange } | null;

function Provider({ domain, name }: Readonly<{ domain: string; name: string }>) {
  const { org } = usePortal();
  const [round, setRound] = useState(0);
  const data = useApi<ProviderRecords>(`${providerRecordsPath(org.slug, domain)}?round=${round}`);
  const [editing, setEditing] = useState<RecordDraft | 'new' | null>(null);
  const [work, setWork] = useState<Work>(null);
  const [moving, setMoving] = useState(false);
  const again = () => setRound((r) => r + 1);
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  if (!data.data) return <Loading />;
  const { records, nameservers } = data.data;
  return (
    <Stack spacing={2} sx={{ mt: 2 }}>
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', gap: 1 }}>
        <Button variant="contained" color="inherit" onClick={() => setEditing('new')}>Add a record</Button>
        <Button variant="outlined" color="inherit" onClick={() => setMoving(true)}>Move to another provider</Button>
      </Stack>
      {nameservers.length > 0 && <Alert severity="info">Name servers: {nameservers.join(', ')}</Alert>}
      <Rows
        label={`Records of ${name}`} head={['Type', 'Name', 'Value', 'Written down', '']} empty="The provider has no record for this domain."
        rows={records.map((r) => ({
          key: r.id,
          cells: [
            r.type, r.relative, <Value key="v" text={r.priority === null ? r.content : `${r.priority} ${r.content}`} />, <Value key="l" text={r.listed ? 'Yes' : 'No'} />,
            <Stack key="a" direction="row" spacing={0.5}>
              <Button size="small" color="inherit" aria-label={`Change ${r.type} ${r.relative}`} onClick={() => setEditing(draft(r))}>Change</Button>
              <Button size="small" color="error" aria-label={`Delete ${r.type} ${r.relative}`} onClick={() => setWork({ kind: 'delete', change: { action: 'delete', id: r.id } })}>Delete</Button>
            </Stack>,
          ],
        }))}
      />
      <Changes domain={domain} round={round} />
      {editing && <RecordDialog start={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onNext={(record) => { setEditing(null); setWork({ kind: 'save', change: { action: 'save', record } }); }} />}
      {work && <ConfirmDialog domain={domain} change={work.change} onClose={() => setWork(null)} onDone={() => { setWork(null); again(); }} />}
      {moving && <MoveDialog domain={domain} onClose={() => setMoving(false)} onDone={() => { setMoving(false); again(); }} />}
    </Stack>
  );
}

const draft = (r: ProviderRecord): RecordDraft => ({ id: r.id, type: r.type, name: r.relative, content: r.content, ttl: r.ttl, priority: r.priority, proxied: r.proxied });

function Value({ text }: Readonly<{ text: string }>) {
  return <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', minWidth: 140 }}>{text}</Typography>;
}

type Closing = Readonly<{ onClose: () => void }>;

function RecordDialog({ start, onClose, onNext }: Closing & Readonly<{ start: RecordDraft | null; onNext: (record: RecordDraft) => void }>) {
  const form = useSchemaForm(dnsRecordSchema, {
    defaultValues: { type: start?.type ?? 'A', name: start?.name ?? '', content: start?.content ?? '', ttl: start?.ttl ?? undefined, priority: start?.priority ?? undefined },
    onSubmit: (v) => {
      onNext({ id: start?.id, proxied: start?.proxied, type: v.type, name: v.name, content: v.content, ttl: v.ttl, priority: v.priority });
    },
  });
  return (
    <FormDialog form={form} title={start ? 'Change a record' : 'Add a record'} description="You see what will change before it is done." submitLabel="Look at the change" onClose={onClose}>
      <FormSelect name="type" label="Type" options={TYPES} />
      <FormText name="name" label="Name" hint="@ for the domain itself, or a name such as www or api." />
      <FormText name="content" label="Value" hint="An address, a host name or the text of the record." />
      <FormNumber name="ttl" label="Time to live (seconds)" hint="Leave empty for the provider's usual. 1 means automatic." />
      <FormNumber name="priority" label="Priority" hint="Only for mail records: a lower number is asked first." />
    </FormDialog>
  );
}

/** What a record is, in a line. */
const line = (r: Record<string, unknown> | null) => (r ? `${String(r.type)} ${String(r.name)} ${r.priority === null || r.priority === undefined ? '' : `${String(r.priority)} `}${String(r.content)}` : '—');

function ConfirmDialog({ domain, change, onClose, onDone }: Closing & Readonly<{ domain: string; change: DnsChange; onDone: () => void }>) {
  const { org } = usePortal();
  const [seen, setSeen] = useState<DnsPreview | null>(null);
  const [problem, setProblem] = useState('');
  useEffect(() => {
    previewDnsChange(org.slug, domain, change).then(setSeen, (e: unknown) => setProblem(message(e)));
  }, [org.slug, domain, change]);
  const form = useSchemaForm(dnsConfirmSchema, {
    defaultValues: { reason: '', confirm: false },
    onSubmit: async (v) => {
      await applyDnsChange(org.slug, domain, { ...change, reason: v.reason, confirm: v.confirm });
      notifySuccess('Done at the provider.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={change.action === 'delete' ? 'Delete this record?' : 'Save this record?'} description="Nothing is changed until you confirm." submitLabel={change.action === 'delete' ? 'Delete it' : 'Save it'} onClose={onClose}>
      {problem && <Alert severity="error">{problem}</Alert>}
      {!problem && !seen && <Loading />}
      {seen && (
        <Stack spacing={0.5}>
          <Typography variant="body2">Now: {line(seen.before)}</Typography>
          <Typography variant="body2">After: {line(seen.after)}</Typography>
          {seen.warnings.map((w) => <Alert key={w} severity="warning">{w}</Alert>)}
        </Stack>
      )}
      <FormText name="reason" label="Why" hint="Written down with your name, so the team knows later." />
      <FormCheckbox name="confirm" label="I looked at the change and want it done" />
    </FormDialog>
  );
}

function MoveDialog({ domain, onClose, onDone }: Closing & Readonly<{ domain: string; onDone: () => void }>) {
  const { org } = usePortal();
  const [plan, setPlan] = useState<{ plan: DnsMovePlan; input: DnsMoveInput } | null>(null);
  const form = useSchemaForm(dnsMoveSchema, { defaultValues: { from: '', to: '' }, onSubmit: async (v) => setPlan({ plan: await planDnsMove(org.slug, domain, v), input: v }) });
  if (plan) return <MoveCopy domain={domain} {...plan} onClose={onClose} onDone={onDone} />;
  return (
    <FormDialog form={form} title="Move the records to another provider" description="Reads the records at the first connection and shows what would be copied to the second. Nothing is written yet." submitLabel="Show the plan" onClose={onClose}>
      <FormText name="from" label="Connection now" hint="The id of the DNS connection in Integrations that has the domain today." />
      <FormText name="to" label="Connection to move to" hint="The id of the connection of the new provider, such as Cloudflare. Add the domain there first." />
    </FormDialog>
  );
}

function MoveCopy({ domain, plan, input, onClose, onDone }: Closing & Readonly<{ domain: string; plan: DnsMovePlan; input: DnsMoveInput; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(dnsConfirmSchema, {
    defaultValues: { reason: '', confirm: false },
    onSubmit: async (v) => {
      const done = await applyDnsMove(org.slug, domain, { ...input, reason: v.reason, confirm: v.confirm });
      if (done.failed.length > 0) notifyWarning(`Not copied: ${done.failed.map((f) => `${f.type} ${f.name}`).join(', ')}.`);
      else notifySuccess(`${done.copied} records copied. Now change the name servers.`);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Copy ${plan.copy.length} records`} description={`The records of ${plan.domain} are written to the new provider. The old ones stay where they are.`} submitLabel="Copy the records" onClose={onClose}>
      <Stack component="ol" spacing={0.5} sx={{ m: 0, pl: 2.5 }}>
        {plan.steps.map((s) => <Typography key={s} component="li" variant="body2">{s}</Typography>)}
      </Stack>
      {plan.nameservers.length > 0 && <Alert severity="info">Name servers of the new provider: {plan.nameservers.join(', ')}</Alert>}
      {plan.left.length > 0 && <Alert severity="info">Not copied: {plan.left.map((l) => `${l.type} ${l.name} (${l.why})`).join(' ')}</Alert>}
      <FormText name="reason" label="Why" hint="Written down with your name." />
      <FormCheckbox name="confirm" label="I looked at the plan and want the records copied" />
    </FormDialog>
  );
}

function Changes({ domain, round }: Readonly<{ domain: string; round: number }>) {
  const { org } = usePortal();
  const data = useApi<{ items: DnsHistoryLine[] }>(`${dnsHistoryPath(org.slug, domain)}?round=${round}`);
  if (!data.data) return null;
  return (
    <Rows
      label="Changes made here" head={['When', 'Who', 'What', 'Result']} empty="Nothing was changed from here yet."
      rows={data.data.items.map((h) => ({
        key: h.id,
        cells: [h.at, h.by, <Value key="w" text={`${h.action}: ${h.reason}`} />, <Value key="o" text={h.ok ? 'Done' : (h.error ?? 'Failed')} />],
      }))}
    />
  );
}
