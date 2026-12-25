/**
 * Ready-made scenarios: a wording for everything that can start one. The ticked ones are written as templates, sent to
 * WhatsApp for approval one after the other, and switch themselves on once they are approved.
 */
import { errorMessage, FormDialog, FormSelect, FormText, notifySuccess, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { count, Loading, Problem } from './common.tsx';
import { readySchema } from './schemas.ts';
import { type Account, accountsPath, type Happening, saveScenarioPicture, type Scenarios, setUpReady } from './whatsappApi.ts';

type Props = Readonly<{ all: Scenarios; onClose: () => void; onSaved: (all: Scenarios) => void }>;

function Choice({ all, accounts, onClose, onSaved }: Props & Readonly<{ accounts: Account[] }>) {
  const { org } = usePortal();
  const able = accounts.filter((a) => a.works && !a.templates.writes);
  const used = new Set(all.items.map((s) => s.event));
  const [open] = useState(() => all.happenings.filter((h) => !used.has(h.id)));
  const [chosen, setChosen] = useState<string[]>([]);
  const [at, setAt] = useState('');
  const [failed, setFailed] = useState<Array<[Happening, string]>>([]);
  const left = open.filter((h) => !used.has(h.id));
  const form = useSchemaForm(readySchema, {
    defaultValues: { connection: (able.find((a) => a.isDefault) ?? able[0])?.id ?? '', picture: all.picture },
    onSubmit: async ({ connection, picture }) => {
      if (picture !== all.picture) onSaved(await saveScenarioPicture(org.slug, picture));
      const wanted = left.filter((h) => chosen.includes(h.id));
      const wrong: Array<[Happening, string]> = [];
      setFailed([]);
      for (const [n, h] of wanted.entries()) {
        setAt(`Sending ${n + 1} of ${wanted.length}: ${h.label}`);
        try {
          onSaved(await setUpReady(org.slug, h.id, connection));
        } catch (e) {
          wrong.push([h, errorMessage(e)]);
        }
      }
      setAt('');
      setFailed(wrong);
      setChosen(wrong.map(([h]) => h.id));
      if (wrong.length < wanted.length) notifySuccess(`${count(wanted.length - wrong.length)} sent to WhatsApp for approval.`);
      if (wrong.length === 0) onClose();
    },
  });
  const every = left.length > 0 && left.every((h) => chosen.includes(h.id));
  return (
    <FormDialog
      title="Ready-made scenarios" submitLabel="Send for approval" busyLabel="Sending…" form={form} onClose={onClose} disabled={chosen.length === 0 || able.length === 0}
      description="Tick what your customers should hear about. Each text goes to WhatsApp for approval, and is sent by itself from the moment it is approved. You can change a text later under WhatsApp templates."
    >
      {able.length === 0 && <Alert severity="info">No connection can send templates for approval. Connect WhatsApp in Integrations first.</Alert>}
      <FormSelect name="connection" label="WhatsApp connection" options={able.map((a) => ({ value: a.id, label: `${a.name} (${a.provider})` }))} />
      <FormText name="picture" label="Picture above the texts" hint="Not needed. A public address that starts with https://. It also stands above every scenario with a picture that names none." />
      {left.length === 0 ? <Alert severity="info">Everything has its scenario already.</Alert> : (
        <Box component="ul" aria-label="Ready-made texts" sx={{ listStyle: 'none', m: 0, p: 0 }}>
          <li><FormControlLabel control={<Checkbox checked={every} indeterminate={!every && chosen.length > 0} onChange={() => setChosen(every ? [] : left.map((h) => h.id))} />} label="All of them" /></li>
          {left.map((h) => (
            <Box component="li" key={h.id} sx={{ py: 0.5, borderTop: 1, borderColor: 'divider' }}>
              <FormControlLabel
                control={<Checkbox checked={chosen.includes(h.id)} onChange={(_, on) => setChosen((now) => (on ? [...now, h.id] : now.filter((id) => id !== h.id)))} />}
                label={`${h.group}: ${h.label}`}
              />
              <Typography variant="body2" color="text.secondary" sx={{ pl: 4 }}>{h.ready}</Typography>
            </Box>
          ))}
        </Box>
      )}
      {at && <Typography variant="body2" role="status">{at}</Typography>}
      {failed.map(([h, why]) => <Alert key={h.id} severity="error">{h.label}: {why}</Alert>)}
    </FormDialog>
  );
}

export function ReadyScenarios(props: Props) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<{ items: Account[] }>(accountsPath(org.slug));
  if (error) return <Problem error={error} retry={reload} />;
  return data ? <Choice {...props} accounts={data.items} /> : <Loading />;
}
