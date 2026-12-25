/** Campaign mail preferences: who opted out of what, who came back, where the change was made, and the full log. */
import { canManage, formatDateTime, FormDialog, FormRadio, FormSelect, FormText, ScrollBox, SectionHeader, Stat, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { preferencesPath, setPreference, type PreferenceSummary } from './api.ts';
import { choices, Empty, Loading, Problem } from './common.tsx';
import { preferenceSchema } from './schemas.ts';

const SOURCES: Record<string, string> = { link: 'Unsubscribe link', reply: 'Answer by email', whatsapp: 'STOP on WhatsApp', team: 'By the team', other: 'Other' };
const CATEGORIES: Array<[string, string]> = [['marketing', 'Marketing'], ['service', 'Service updates'], ['notification', 'Notifications'], ['support', 'Support']];
const NAMES: Record<string, string> = { ...Object.fromEntries(CATEGORIES), whatsapp: 'WhatsApp' };

export function Preferences({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const [days, setDays] = useState(30);
  const sum = useApi<PreferenceSummary>(preferencesPath(org.slug, days));
  const [changing, setChanging] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const manager = canManage(session, org);

  if (sum.loading && !sum.data) return <Loading />;
  if (sum.error && !sum.data) return <Problem error={sum.error} retry={sum.reload} />;
  const s = sum.data;
  if (!s) return null;

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Every email has an unsubscribe link. Receipts, sign-in codes and legal notices always go out."
        actions={manager && <Button variant="contained" onClick={() => setChanging(true)}>Change a preference</Button>}
      />
      {note && <Alert severity="success" onClose={() => setNote(null)}>{note}</Alert>}
      <TextField select label="Range" value={days} onChange={(e) => setDays(Number(e.target.value))} size="small" sx={{ width: 180 }}>
        <MenuItem value={7}>Last 7 days</MenuItem>
        <MenuItem value={30}>Last 30 days</MenuItem>
        <MenuItem value={90}>Last 90 days</MenuItem>
        <MenuItem value={365}>Last year</MenuItem>
      </TextField>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
        <Stat label="Opt-outs" value={s.optOuts} hint="In this range" />
        <Stat label="Came back" value={s.cameBack} hint="Opted in again" />
        <Stat label="People opted out" value={s.peopleOptedOut} hint="Of at least one kind, now" />
        <Stat label="Fully opted out" value={s.fullyOptedOut} hint="Of every optional kind, now" />
      </Box>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' } }}>
        <Paper variant="outlined" sx={{ p: 2 }}>
          <Typography variant="h3" component="h2" gutterBottom>By kind of mail</Typography>
          {s.byCategory.length === 0 ? <Empty>No changes in this range.</Empty> : (
            <ScrollBox label="By kind of mail">
              <Table size="small" aria-label="By kind of mail">
                <TableHead><TableRow><TableCell>Kind</TableCell><TableCell align="right">Opt-outs</TableCell><TableCell align="right">Opt-ins</TableCell></TableRow></TableHead>
                <TableBody>{s.byCategory.map((c) => <TableRow key={c.category}><TableCell>{c.label}</TableCell><TableCell align="right">{c.optOuts}</TableCell><TableCell align="right">{c.optIns}</TableCell></TableRow>)}</TableBody>
              </Table>
            </ScrollBox>
          )}
        </Paper>
        <Paper variant="outlined" sx={{ p: 2 }}>
          <Typography variant="h3" component="h2" gutterBottom>Where it was changed</Typography>
          {s.bySource.length === 0 ? <Empty>No changes in this range.</Empty> : (
            <ScrollBox label="Where it was changed">
              <Table size="small" aria-label="Where it was changed">
                <TableHead><TableRow><TableCell>Made from</TableCell><TableCell align="right">Opt-outs</TableCell><TableCell align="right">Opt-ins</TableCell></TableRow></TableHead>
                <TableBody>{s.bySource.map((c) => <TableRow key={c.source}><TableCell>{SOURCES[c.source] ?? c.source}</TableCell><TableCell align="right">{c.optOuts}</TableCell><TableCell align="right">{c.optIns}</TableCell></TableRow>)}</TableBody>
              </Table>
            </ScrollBox>
          )}
        </Paper>
      </Box>
      <Paper variant="outlined" sx={{ p: 2 }}>
        <Typography variant="h3" component="h2" gutterBottom>Log</Typography>
        {s.log.length === 0 ? <Empty>Nobody has changed their mail preferences yet.</Empty> : (
          <ScrollBox label="Preference log">
            <Table size="small" aria-label="Preference log">
              <TableHead>
                <TableRow><TableCell>When</TableCell><TableCell>Person</TableCell><TableCell>Category</TableCell><TableCell>Action</TableCell><TableCell>Made from</TableCell><TableCell>How</TableCell><TableCell>Why</TableCell></TableRow>
              </TableHead>
              <TableBody>
                {s.log.map((e) => (
                  <TableRow key={`${e.at}-${e.email}-${e.category}`}>
                    <TableCell>{formatDateTime(e.at)}</TableCell>
                    <TableCell>{e.name ? `${e.name} (${e.email})` : e.email}</TableCell>
                    <TableCell>{e.label ?? NAMES[e.category]}</TableCell>
                    <TableCell>{e.action === 'opt-out' ? 'Opt-out' : 'Opt-in'}</TableCell>
                    <TableCell>{SOURCES[e.via] ?? e.via}</TableCell>
                    <TableCell>{e.via === 'link' ? 'Email link' : e.by}</TableCell>
                    <TableCell>{e.reason ?? '—'}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Paper>
      {changing && (
        <PreferenceDialog
          onClose={() => setChanging(false)}
          onDone={(n) => {
            setChanging(false);
            setNote(`${n} contact${n === 1 ? '' : 's'} changed`);
            sum.reload();
          }}
        />
      )}
    </Stack>
  );
}

export function PreferenceDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (changed: number) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(preferenceSchema, {
    defaultValues: { email: '', category: 'marketing', enabled: 'false', reason: '' },
    onSubmit: async ({ reason, ...values }) => onDone((await setPreference(org.slug, { ...values, ...(reason ? { reason } : {}) })).changed),
  });
  return (
    <FormDialog title="Change a preference" description="For a request made by phone or in person. It applies to every contact with this email." submitLabel="Save" onClose={onClose} form={form}>
      <FormText name="email" label="Email" />
      <FormSelect name="category" label="Kind of mail" options={choices(CATEGORIES)} />
      <FormRadio name="enabled" label="Change" row options={[{ value: 'false', label: 'Opt out' }, { value: 'true', label: 'Opt back in' }]} />
      <FormText name="reason" label="Why" />
    </FormDialog>
  );
}
