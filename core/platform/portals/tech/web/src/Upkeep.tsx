/** Filling the platform team's lists from what exists: packages from a manifest, keys from an example file or the server. */
import { Card, FormDialog, FormSelect, FormSwitch, FormText, usePortal, useSchemaForm, useWatch } from '@dashapp/platform-ui';
import Typography from '@mui/material/Typography';
import { compareKeys, importKeys, importPackages, type Drift } from './api.ts';
import { Rows } from './common.tsx';
import { compareKeysSchema, ENVIRONMENT_LABELS, keyNamesIn, keyNamesSchema, manifestSchema } from './schemas.ts';

type Props = Readonly<{ onClose: () => void; onDone: (text: string) => void }>;
const ENVIRONMENTS = Object.entries(ENVIRONMENT_LABELS).map(([value, label]) => ({ value, label }));
const paste = { multiline: true, minRows: 6, maxRows: 16, slotProps: { htmlInput: { spellCheck: false, style: { fontFamily: 'monospace' } } } };

export function ImportPackages({ onClose, onDone }: Props) {
  const { org } = usePortal();
  const form = useSchemaForm(manifestSchema, {
    defaultValues: { project: '', text: '' },
    onSubmit: async (v) => {
      const r = await importPackages(org.slug, v);
      onDone(`${r.found} packages in the file: ${r.added} new, ${r.updated} changed, ${r.removed} no longer there.`);
    },
  });
  return (
    <FormDialog title="Import packages" description="The list of this project becomes exactly what its file declares." submitLabel="Import" maxWidth="md" onClose={onClose} form={form}>
      <FormText name="project" label="Project" required autoFocus hint="Such as Web shop or Billing server." />
      <FormText name="text" label="package.json or Cargo.toml" required {...paste} />
    </FormDialog>
  );
}

/** How many names the pasted file holds: nothing but these names leaves the browser. */
function Found({ text }: Readonly<{ text: string }>) {
  const { length } = keyNamesIn(text);
  return <Typography variant="body2" color="text.secondary">{length === 0 ? 'No name found yet.' : `${length} names found. Only the names are sent, never a value.`}</Typography>;
}

export function ImportKeys({ onClose, onDone }: Props) {
  const { org } = usePortal();
  const form = useSchemaForm(keyNamesSchema, {
    defaultValues: { service: '', environment: 'production', text: '', present: false },
    onSubmit: async ({ text, ...v }) => {
      const r = await importKeys(org.slug, { ...v, names: keyNamesIn(text) });
      onDone(`${r.added} keys added, ${r.already} were listed already${r.managed ? `, ${r.managed} left out because Integrations keeps them` : ''}.`);
    },
  });
  const text = useWatch({ control: form.control, name: 'text' });
  return (
    <FormDialog title="Add keys from a file" submitLabel="Add keys" maxWidth="md" onClose={onClose} form={form}>
      <FormText name="service" label="Service" required autoFocus hint="The program that reads these keys. Keys of outside services (Slack, mail, payments, AI, storage) are kept in Integrations and are left out." />
      <FormSelect name="environment" label="Environment" options={ENVIRONMENTS} />
      <FormText name="text" label="Example file (.env)" required {...paste} />
      <Found text={text} />
      <FormSwitch name="present" label="These keys have a value there" />
    </FormDialog>
  );
}

export function CompareKeys({ onClose, onDone }: Props) {
  const { org } = usePortal();
  const form = useSchemaForm(compareKeysSchema, {
    defaultValues: { environment: 'production' },
    onSubmit: async (v) => {
      const r = await compareKeys(org.slug, v.environment);
      onDone(`Compared with this server: ${r.added} keys added, ${r.nowSet} now set, ${r.nowMissing} now missing.`);
    },
  });
  return (
    <FormDialog title="Compare with this server" description="The names in the server's keys file are compared with the list. Values are not read out." submitLabel="Compare" onClose={onClose} form={form}>
      <FormSelect name="environment" label="This server is" options={ENVIRONMENTS} />
    </FormDialog>
  );
}

/** The same package at different ranges in different projects. */
export function DriftCard({ drift }: Readonly<{ drift: Drift[] }>) {
  return (
    <Card title="Not the same everywhere">
      <Rows
        label="Not the same everywhere" head={['Package', 'Registry', 'Declared']} empty="Every project declares the same ranges."
        rows={drift.map((d) => ({
          key: `${d.registry}/${d.package}`,
          cells: [d.package, d.registry, <ul key="r" style={{ margin: 0, paddingInlineStart: '1.2em' }}>{d.ranges.map((r) => <li key={r.range}>{r.range} in {r.projects.join(', ')}</li>)}</ul>],
        }))}
      />
    </Card>
  );
}
