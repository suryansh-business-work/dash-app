import { FormDialog, FormSelect, FormSwitch, FormText, SectionHeader, errorMessage, notifySuccess, useApi, useConfirm, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import DeleteOutlineIcon from '@mui/icons-material/DeleteOutlined';
import EditOutlinedIcon from '@mui/icons-material/EditOutlined';
import { Alert, Box, Button, CircularProgress, IconButton, MenuItem, Stack, Table, TableBody, TableCell, TableHead, TableRow, TextField, Typography } from '@mui/material';
import { useCallback, useEffect, useState } from 'react';
import { connectionsPath, runWork } from './api.ts';
import { dnsSchema } from './schemas.ts';
import type { ConnectionList, DnsPreview, DnsRecord } from './types.ts';

const TYPES = ['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS'].map((value) => ({ value, label: value }));
const line = (r: DnsRecord | null | undefined) => (r ? `${r.type} ${r.name} → ${r.content}${r.priority === null ? '' : ` (priority ${r.priority})`}, ttl ${r.ttl === 1 ? 'auto' : r.ttl}` : 'Nothing');

/** What a change would do, before it is done. */
function Preview({ preview }: Readonly<{ preview: DnsPreview }>) {
  return (
    <Alert severity="info" aria-label="Preview">
      <Typography variant="subtitle2">{{ create: 'This adds a record.', update: 'This changes a record.', delete: 'This deletes a record.' }[preview.action]}</Typography>
      <Typography variant="body2">Now: {line(preview.before)}</Typography>
      {preview.action !== 'delete' && <Typography variant="body2">After: {line(preview.after)}</Typography>}
    </Alert>
  );
}

type Edit = { record: DnsRecord | null };

/** Adds or changes a record: the first press shows what would change, the second does it. */
function RecordDialog({ org, connection, domain, record, cloudflare, onClose, onDone }: Readonly<{ org: string; connection: string; domain: string; record: DnsRecord | null; cloudflare: boolean; onClose: () => void; onDone: () => void }>) {
  const [preview, setPreview] = useState<DnsPreview | null>(null);
  const form = useSchemaForm(dnsSchema, {
    defaultValues: { type: record?.type ?? 'A', name: record?.name ?? '', content: record?.content ?? '', ttl: record?.ttl ?? 1, priority: record?.priority === null || record === null ? '' : String(record.priority), proxied: record?.proxied ?? false },
    onSubmit: async (v) => {
      const body = { id: record?.id ?? '', type: v.type, name: v.name, content: v.content, ttl: v.ttl, priority: v.priority === '' ? null : Number(v.priority), proxied: cloudflare ? v.proxied : null };
      if (!preview) {
        setPreview(await runWork<DnsPreview>(org, connection, 'dns.save', { domain, record: body, dryRun: true }));
        return;
      }
      await runWork(org, connection, 'dns.save', { domain, record: body });
      notifySuccess(record ? 'The record was changed.' : 'The record was added.');
      onDone();
    },
  });
  // A changed form is a new change: it has to be previewed again.
  useEffect(() => form.subscribe({ formState: { values: true }, callback: () => setPreview(null) }), [form]);
  return (
    <FormDialog form={form} title={record ? 'Change the record' : 'Add a record'} submitLabel={preview ? 'Save the change' : 'Preview'} busyLabel="Working…" maxWidth="xs" onClose={onClose}>
      <FormSelect name="type" label="Type" options={TYPES} />
      <FormText name="name" label="Name" required hint="@ for the domain itself, or like www." />
      <FormText name="content" label="Points to or says" required />
      {form.watch('type') === 'MX' && <FormText name="priority" label="Priority" required hint="Lower numbers are tried first, like 10." />}
      <MoreFields title={t('Advanced options')}>
        <Stack spacing={2.5}>
          <FormText name="ttl" label="TTL (seconds)" hint="1 is automatic; otherwise 30 to 86400." />
          {cloudflare && ['A', 'AAAA', 'CNAME'].includes(form.watch('type')) && <FormSwitch name="proxied" label="Send traffic through Cloudflare" />}
        </Stack>
      </MoreFields>
      {preview && <Preview preview={preview} />}
    </FormDialog>
  );
}

/** The DNS records of the organization's domains, read and changed through its Domain control connection. */
export function DnsPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const list = useApi<ConnectionList>(connectionsPath(org.slug));
  const [chosen, setChosen] = useState('');
  const [domain, setDomain] = useState('');
  const [domains, setDomains] = useState<string[] | null>(null);
  const [records, setRecords] = useState<DnsRecord[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [edit, setEdit] = useState<Edit | null>(null);
  const [said, setSaid] = useState<string | null>(null);

  const connections = (list.data?.connections ?? []).filter((c) => c.slot === 'domains' && c.active);
  const connection = connections.find((c) => c.id === chosen) ?? connections.find((c) => c.isDefault) ?? connections[0];
  const id = connection?.id ?? '';

  useEffect(() => {
    if (!id) return;
    setDomains(null);
    setDomain('');
    setError(null);
    runWork<{ domains: { name: string }[] }>(org.slug, id, 'dns.domains').then(
      (r) => {
        setDomains(r.domains.map((d) => d.name));
        setDomain(r.domains[0]?.name ?? '');
      },
      (err: unknown) => setError(errorMessage(err)),
    );
  }, [org.slug, id]);

  const load = useCallback(async () => {
    if (!id || !domain) return;
    setRecords(null);
    try {
      setRecords((await runWork<{ records: DnsRecord[] }>(org.slug, id, 'dns.records', { domain })).records);
    } catch (err) {
      setError(errorMessage(err));
    }
  }, [org.slug, id, domain]);
  useEffect(() => void load(), [load]);

  async function remove(r: DnsRecord) {
    try {
      const preview = await runWork<DnsPreview>(org.slug, id, 'dns.delete', { domain, id: r.id, dryRun: true });
      const yes = await confirm({ title: 'Delete this record?', message: <Preview preview={preview} />, destructive: true });
      if (!yes) return;
      await runWork(org.slug, id, 'dns.delete', { domain, id: r.id });
      setSaid('The record was deleted.');
      void load();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  if (list.error) return <Alert severity="error">{errorMessage(list.error)}</Alert>;
  if (!list.data) {
    return (
      <Box sx={{ display: 'grid', placeItems: 'center', py: 6 }}>
        <CircularProgress size={24} aria-label="Loading" />
      </Box>
    );
  }
  const manager = list.data.canManage || (list.data.manages ?? []).includes('domains');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The DNS records of your domains, at Cloudflare, GoDaddy or DigitalOcean. Every change is previewed first and written to the Deliveries." />
      {error && (
        <Alert severity="error" onClose={() => setError(null)}>
          {error}
        </Alert>
      )}
      {said && (
        <Alert severity="success" onClose={() => setSaid(null)}>
          {said}
        </Alert>
      )}
      {connections.length === 0 ? (
        <Typography color="text.secondary">Connect Cloudflare, GoDaddy or DigitalOcean under Connections, in Domain control.</Typography>
      ) : (
        <>
          <Stack direction="row" sx={{ gap: 1.5, flexWrap: 'wrap' }}>
            <TextField select size="small" label="Connection" value={id} onChange={(e) => setChosen(e.target.value)} sx={{ minWidth: 220 }}>
              {connections.map((c) => (
                <MenuItem key={c.id} value={c.id}>
                  {c.name}
                </MenuItem>
              ))}
            </TextField>
            <TextField select size="small" label="Domain" value={domain} onChange={(e) => setDomain(e.target.value)} sx={{ minWidth: 220 }} disabled={!domains?.length}>
              {(domains ?? []).map((d) => (
                <MenuItem key={d} value={d}>
                  {d}
                </MenuItem>
              ))}
            </TextField>
            {manager && (
              <Button variant="contained" onClick={() => setEdit({ record: null })} disabled={!domain}>
                Add a record
              </Button>
            )}
          </Stack>
          {domains && domains.length === 0 && <Typography color="text.secondary">This connection reaches no domain.</Typography>}
          {domain && !records && !error && <CircularProgress size={24} aria-label="Loading records" />}
          {records && (
            <Table size="small" aria-label="Records">
              <TableHead>
                <TableRow>
                  <TableCell>Type</TableCell>
                  <TableCell>Name</TableCell>
                  <TableCell>Points to or says</TableCell>
                  <TableCell>TTL</TableCell>
                  <TableCell />
                </TableRow>
              </TableHead>
              <TableBody>
                {records.map((r) => (
                  <TableRow key={r.id}>
                    <TableCell>{r.type}</TableCell>
                    <TableCell>{r.name}</TableCell>
                    <TableCell sx={{ wordBreak: 'break-all' }}>{r.priority === null ? r.content : `${r.priority} ${r.content}`}</TableCell>
                    <TableCell>{r.ttl === 1 ? 'auto' : r.ttl}</TableCell>
                    <TableCell align="right">
                      {manager && (
                        <>
                          <IconButton aria-label={`Change ${r.type} ${r.name}`} onClick={() => setEdit({ record: r })}>
                            <EditOutlinedIcon />
                          </IconButton>
                          <IconButton aria-label={`Delete ${r.type} ${r.name}`} onClick={() => void remove(r)}>
                            <DeleteOutlineIcon />
                          </IconButton>
                        </>
                      )}
                    </TableCell>
                  </TableRow>
                ))}
                {records.length === 0 && (
                  <TableRow>
                    <TableCell colSpan={5}>No records of these types.</TableCell>
                  </TableRow>
                )}
              </TableBody>
            </Table>
          )}
        </>
      )}
      {edit && (
        <RecordDialog
          key={edit.record?.id ?? 'new'} org={org.slug} connection={id} domain={domain} record={edit.record} cloudflare={connection?.provider === 'cloudflare'}
          onClose={() => setEdit(null)}
          onDone={() => {
            setEdit(null);
            void load();
          }}
        />
      )}
    </Stack>
  );
}
