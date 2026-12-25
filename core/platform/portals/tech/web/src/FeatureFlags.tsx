/**
 * Feature flags: groups with the flags inside them, an on/off switch on each, the editor (key, targeting, rollout),
 * a look-up by words, group or state, export and import as a JSON file (with a preview of what would change), and a
 * check of what one person gets. A protected flag is changed and deleted by owners and admins only.
 */
import {
  Card, check, Form, FormDate, FormDialog, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, ScrollBox, SectionHeader, StatusChip, useApi, useConfirm, usePortal,
  useSchemaForm, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import {
  createFlag, deleteFlag, evaluateFlags, exportFlags, flagsPath, importFlags, list, num, previewImport, str, toggleFlag, updateFlag,
  type Decision, type FlagRow, type PlanRow,
} from './api.ts';
import { Empty, Loading, message, Problem, Rows as PlainTable, Status, More } from './common.tsx';
import { ENVIRONMENT_LABELS, ENVIRONMENTS, evaluateSchema, flagSchema } from './schemas.ts';

type Rows = { items: FlagRow[] };

/** Groups first, each followed by the flags inside it; then flags in no group. */
export function ordered(items: FlagRow[]): Array<{ flag: FlagRow; depth: number }> {
  const byKey = (a: FlagRow, b: FlagRow) => str(a.values.key).localeCompare(str(b.values.key));
  const top = items.filter((f) => !str(f.values.group)).sort(byKey);
  const out: Array<{ flag: FlagRow; depth: number }> = [];
  for (const f of top) {
    out.push({ flag: f, depth: 0 });
    for (const c of items.filter((x) => str(x.values.group) === f.id).sort(byKey)) out.push({ flag: c, depth: 1 });
  }
  // Flags whose group is gone still show, at the end.
  for (const f of items) if (!out.some((o) => o.flag.id === f.id)) out.push({ flag: f, depth: 1 });
  return out;
}

/** The flags to show: the words in the key, name, owner or description, and the state. A group stays with its flags. */
export function found(items: FlagRow[], words: string, state: string): FlagRow[] {
  const q = words.trim().toLowerCase();
  const fits = (f: FlagRow) => ['key', 'name', 'owner', 'description'].some((k) => str(f.values[k]).toLowerCase().includes(q)) && (!state || f.effective === (state === 'live'));
  const keep = new Set(items.filter(fits).flatMap((f) => [f.id, str(f.values.group)]));
  return items.filter((f) => keep.has(f.id));
}

function download(name: string, data: unknown) {
  const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

export function FeatureFlags({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const flags = useApi<Rows>(flagsPath(org.slug));
  const confirm = useConfirm();
  const [editing, setEditing] = useState<FlagRow | 'new' | null>(null);
  const [plan, setPlan] = useState<{ file: unknown; rows: PlanRow[] } | null>(null);
  const [words, setWords] = useState('');
  const [state, setState] = useState('');
  const [notice, setNotice] = useState<{ tone: 'success' | 'error'; text: string } | null>(null);

  if (flags.loading && !flags.data) return <Loading />;
  if (flags.error && !flags.data) return <Problem error={flags.error} retry={flags.reload} />;
  const items = flags.data!.items;
  const shown = found(items, words, state);

  const toggle = async (f: FlagRow, enabled: boolean) => {
    try {
      await toggleFlag(org.slug, f.id, enabled, f.version);
    } catch (e) {
      setNotice({ tone: 'error', text: message(e) });
    }
    flags.reload();
  };
  const remove = async (f: FlagRow) => {
    const sure = await confirm({ title: `Delete ${str(f.values.key)}?`, message: 'Apps that ask for it get "off".', confirmLabel: 'Delete', destructive: true });
    if (!sure) return;
    try {
      await deleteFlag(org.slug, f.id);
      setNotice({ tone: 'success', text: `Deleted ${str(f.values.key)}.` });
    } catch (e) {
      setNotice({ tone: 'error', text: message(e) });
    }
    flags.reload();
  };
  const runExport = async () => {
    try {
      download(`feature-flags-${org.slug}.json`, await exportFlags(org.slug));
    } catch (e) {
      setNotice({ tone: 'error', text: message(e) });
    }
  };
  const runImport = async (file: File | undefined) => {
    if (!file) return;
    try {
      const parsed: unknown = JSON.parse(await file.text());
      setPlan({ file: parsed, rows: (await previewImport(org.slug, parsed)).plan });
    } catch (e) {
      setNotice({ tone: 'error', text: e instanceof SyntaxError ? 'That file is not JSON.' : message(e) });
    }
  };
  const importNow = async (file: unknown) => {
    const r = await importFlags(org.slug, file);
    const skipped = r.skipped.length ? ` Not grouped: ${r.skipped.join(' ')}` : '';
    setPlan(null);
    setNotice({ tone: 'success', text: `Imported: ${r.created} new, ${r.updated} updated.${skipped}` });
    flags.reload();
  };

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="A group switches every flag inside it off when it is off. Targeted people get a flag before the rollout share is counted."
        actions={
          <Stack direction="row" spacing={1}>
            <Button color="inherit" onClick={() => void runExport()}>Export</Button>
            <Button component="label" color="inherit">
              Import
              <input hidden type="file" accept="application/json,.json" aria-label="Import file" onChange={(e) => { void runImport(e.target.files?.[0]); e.target.value = ''; }} />
            </Button>
            <Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New flag</Button>
          </Stack>
        }
      />
      {notice && <Alert severity={notice.tone} onClose={() => setNotice(null)}>{notice.text}</Alert>}
      <Card title="Flags">
        {items.length > 0 && (
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ mb: 2 }}>
            <TextField label="Search flags" type="search" value={words} onChange={(e) => setWords(e.target.value)} sx={{ minWidth: { sm: 260 } }} />
            <TextField select label="State" value={state} onChange={(e) => setState(e.target.value)} sx={{ minWidth: 160 }}>
              <MenuItem value="">Any</MenuItem>
              <MenuItem value="live">Live</MenuItem>
              <MenuItem value="off">Off</MenuItem>
            </TextField>
          </Stack>
        )}
        {shown.length === 0 ? <Empty>{items.length === 0 ? 'No feature flags yet.' : 'No flag fits.'}</Empty> : (
          <ScrollBox label="Feature flags">
            <Table size="small" aria-label="Feature flags">
              <TableHead>
                <TableRow>
                  <TableCell>Key</TableCell>
                  <TableCell>Name</TableCell>
                  <TableCell>Rollout</TableCell>
                  <TableCell>Environments</TableCell>
                  <TableCell>State</TableCell>
                  <TableCell align="right">On</TableCell>
                  <TableCell align="right">Change</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {ordered(shown).map(({ flag: f, depth }) => (
                  <TableRow key={f.id}>
                    <TableCell sx={{ pl: depth ? 4 : 2, fontFamily: 'monospace' }}>{str(f.values.key)}</TableCell>
                    <TableCell>
                      {str(f.values.name)}
                      {f.children > 0 && <Typography variant="caption" color="text.secondary" component="div">Group of {f.children}</Typography>}
                    </TableCell>
                    <TableCell>{num(f.values.rolloutPercent) ?? 100}%</TableCell>
                    <TableCell>{list(f.values.environments).map((e) => ENVIRONMENT_LABELS[e] ?? e).join(', ') || 'All'}</TableCell>
                    <TableCell>
                      {f.effective ? <StatusChip label="Live" tone="good" /> : <StatusChip label={f.values.enabled === true ? 'Group off' : 'Off'} tone="neutral" />}
                      {f.values.protected === true && <> <StatusChip label="Protected" tone="info" /></>}
                    </TableCell>
                    <TableCell align="right">
                      <Switch checked={f.values.enabled === true} onChange={(_, v) => void toggle(f, v)} slotProps={{ input: { 'aria-label': `Switch ${str(f.values.key)}` } }} />
                    </TableCell>
                    <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>
                      <Button size="small" color="inherit" onClick={() => setEditing(f)}>Edit</Button>
                      <Button size="small" color="error" onClick={() => void remove(f)}>Delete</Button>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <Evaluate />
      {plan && (
        <FormDialog title="Import these flags?" submitLabel="Import" maxWidth="md" onClose={() => setPlan(null)} onSubmit={() => importNow(plan.file)} disabled={plan.rows.every((r) => r.does === 'nothing')}>
          <PlainTable
            label="What the file changes" head={['Key', 'Name', 'What happens', 'Changes']} empty="The file has no flags."
            rows={plan.rows.map((r) => ({ key: r.key, cells: [r.key, r.name, <Status key="s" value={r.does} />, r.changes.map((c) => CHANGES[c]).join(', ') || '—'] }))}
          />
        </FormDialog>
      )}
      {editing && (
        <FlagDialog
          flag={editing === 'new' ? null : editing}
          groups={items.filter((f) => !str(f.values.group) && (editing === 'new' || f.id !== editing.id))}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            flags.reload();
          }}
        />
      )}
    </Stack>
  );
}

const ENVIRONMENT_OPTIONS = ENVIRONMENTS.map((value) => ({ value, label: ENVIRONMENT_LABELS[value]! }));
const CHANGES: Record<string, string> = { name: 'Name', description: 'Description', enabled: 'On or off', rolloutPercent: 'Rollout', group: 'Group' };

function valuesOf(f: FlagRow | null) {
  const v = f?.values ?? {};
  return {
    key: str(v.key), name: str(v.name), description: str(v.description), enabled: v.enabled === true, group: str(v.group),
    rolloutPercent: String(num(v.rolloutPercent) ?? 100), environments: list(v.environments), includeEmails: str(v.includeEmails),
    includeDomains: list(v.includeDomains).join(', '), excludeEmails: str(v.excludeEmails), owner: str(v.owner), removeBy: str(v.removeBy), protected: v.protected === true,
  };
}

export function FlagDialog({ flag, groups, onClose, onDone }: Readonly<{ flag: FlagRow | null; groups: FlagRow[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(flagSchema, {
    defaultValues: valuesOf(flag),
    onSubmit: async ({ key, ...values }) => {
      if (flag) await updateFlag(org.slug, flag.id, flag.version, values);
      else await createFlag(org.slug, { key, ...values });
      onDone();
    },
  });

  return (
    <FormDialog form={form} title={flag ? `Edit ${str(flag.values.key)}` : 'New feature flag'} submitLabel={flag ? 'Save' : 'Create'} onClose={onClose}>
      <FormText name="key" label="Key" hint={flag ? 'A flag’s key cannot change.' : 'What the code checks, such as new-checkout.'} disabled={Boolean(flag)} />
      <FormText name="name" label="Name" />
      <FormSwitch name="enabled" label="On" />
      <More title={t('Who gets it')}>
        <FormSelect name="group" label="Group" none="No group" options={groups.map((g) => ({ value: g.id, label: `${str(g.values.name)} (${str(g.values.key)})` }))} />
        <FormNumber name="rolloutPercent" label="Rollout %" hint="The share of signed-in people who get it." />
        <FormSelect name="environments" label="Environments" hint="Leave empty for every environment." options={ENVIRONMENT_OPTIONS} slotProps={{ select: { multiple: true } }} />
        <FormText name="includeEmails" label="Always on for" hint="One email per line." multiline minRows={2} />
        <FormText name="includeDomains" label="Always on for domains" hint="Such as example.com, separated by commas." />
        <FormText name="excludeEmails" label="Always off for" hint="Wins over everything else." multiline minRows={2} />
      </More>
      <More title={t('Description and ownership')}>
        <FormText name="description" label="Description" multiline minRows={2} />
        <FormText name="owner" label="Owner" />
        <FormDate name="removeBy" label="Remove by" />
        <FormSwitch name="protected" label="Protected: only owners and admins change or delete it" />
      </More>
    </FormDialog>
  );
}

/** What one person gets, flag by flag, and why. */
function Evaluate() {
  const { org } = usePortal();
  const [decisions, setDecisions] = useState<Decision[] | null>(null);
  const form = useSchemaForm(evaluateSchema, {
    defaultValues: { email: '', environment: '' },
    onSubmit: async (person) => setDecisions((await evaluateFlags(org.slug, person)).decisions),
  });
  return (
    <Card title="Check a person">
      <Form form={form} sx={{ mb: 1 }}>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: 'flex-start' }}>
          <FormText name="email" label="Email" fullWidth={false} />
          <FormSelect name="environment" label="Environment" none="Any" options={ENVIRONMENT_OPTIONS} fullWidth={false} sx={{ minWidth: 180 }} />
          <FormSubmit variant="outlined" busyLabel="Checking…">Check</FormSubmit>
        </Stack>
      </Form>
      {decisions && (decisions.length === 0 ? <Empty>No flags to check.</Empty> : (
        <ScrollBox label="Decisions">
          <Table size="small" aria-label="Decisions">
            <TableBody>
              {decisions.map((d) => (
                <TableRow key={d.key}>
                  <TableCell sx={{ fontFamily: 'monospace' }}>{d.key}</TableCell>
                  <TableCell>{d.on ? <StatusChip label="On" tone="good" /> : <StatusChip label="Off" />}</TableCell>
                  <TableCell>{d.reason}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      ))}
    </Card>
  );
}
