/**
 * Mail preferences: who switched which kind of email (or WhatsApp message, or SMS) off, from where and why; one person's
 * preferences today; and a change recorded by hand for someone who asked by phone or reply.
 */
import {
  Card, Form, formatDateTime, FormCheckbox, FormDialog, FormSelect, FormSubmit, FormSwitch, FormText, LogView, ScrollBox, SectionHeader, Stat, StatusChip, useApi, usePortal,
  useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { personPath, preferenceSummaryPath, recordChange, type PersonPreferences, type PreferenceChannel, type PreferenceSummary } from './api.ts';
import { BucketBars, categoryLabel, count, DaysPicker, Empty, Loading, Problem } from './common.tsx';
import { lookupSchema, OPTIONAL, preferenceSchema, REQUIRED } from './schemas.ts';

const REASONS: Record<string, string> = {
  'too-many': 'Too many emails', 'not-relevant': 'Not relevant', 'never-asked': 'Never asked for them', privacy: 'Privacy', other: 'Other',
};
const ORIGINS: Record<string, string> = { app: 'App', website: 'Website', portal: 'Portal', email: 'Email link', whatsapp: 'WhatsApp', import: 'Import', unrecorded: 'Not recorded' };

function ChangeDialog({ org, channel, initialEmail, onClose, onSaved }: Readonly<{ org: string; channel: PreferenceChannel; initialEmail: string; onClose: () => void; onSaved: () => void }>) {
  const form = useSchemaForm(preferenceSchema, {
    defaultValues: { email: initialEmail, phone: '', name: '', category: 'marketing', channel, subscribed: false, origin: 'portal', reason: '', ref: '', note: '', confirm: false },
    onSubmit: async (values) => {
      await recordChange(org, { ...values, reason: values.subscribed ? '' : values.reason });
      onSaved();
    },
  });
  const subscribed = form.watch('subscribed');
  return (
    <FormDialog
      title="Record a preference change"
      description="For someone who asked by phone, reply or in person. Sends obey the latest change for each person and category."
      form={form}
      onClose={onClose}
    >
      <FormText name="email" label="Email" type="email" required />
      {channel !== 'email' && <FormText name="phone" label={channel === 'sms' ? 'Phone number' : 'WhatsApp number'} type="tel" required hint={channel === 'sms' ? 'SMS to this number obey the change.' : 'WhatsApp messages to this number obey the change.'} />}
      <FormSelect name="category" label="Category" options={[...OPTIONAL.map((c) => ({ value: c, label: categoryLabel(c) })), ...REQUIRED.map((c) => ({ value: c, label: `${categoryLabel(c)} (always sent)` }))]} />
      <FormSwitch name="subscribed" label={subscribed ? 'Receives this kind of email' : 'Switched off'} />
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="name" label="Name" />
          {!subscribed && <FormSelect name="reason" label="Reason" none="Not given" options={Object.entries(REASONS).map(([value, label]) => ({ value, label }))} />}
          <FormText name="note" label="Note" multiline minRows={2} />
          <FormCheckbox name="confirm" label="Send the person a message that says what changed" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Person({ org, email, channel }: Readonly<{ org: string; email: string; channel: string }>) {
  const { data, error, reload } = useApi<PersonPreferences>(personPath(org, email, channel));
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  return (
    <Stack spacing={1}>
      <ScrollBox label={`Preferences of ${data.email}`}>
        <Table size="small" aria-label={`Preferences of ${data.email}`}>
          <TableHead>
            <TableRow>
              <TableCell>Category</TableCell>
              <TableCell>Today</TableCell>
              <TableCell>Changed</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            {data.categories.map((c) => (
              <TableRow key={c.category}>
                <TableCell>{categoryLabel(c.category)}{c.optional ? '' : ' (always sent)'}</TableCell>
                <TableCell><StatusChip label={c.subscribed ? 'Receives' : 'Switched off'} tone={c.subscribed ? 'good' : 'warn'} /></TableCell>
                <TableCell>{c.changedAt ? formatDateTime(c.changedAt) : '—'}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </ScrollBox>
      <Typography variant="caption" color="text.secondary">
        {data.history.length ? `${data.history.length} change${data.history.length === 1 ? '' : 's'} on record.` : 'No change on record: this person receives everything.'}
      </Typography>
    </Stack>
  );
}

export function MailPreferences({ title }: Readonly<{ title: string }>) {
  const { org, definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'preference-changes')!;
  const [days, setDays] = useState(30);
  const [channel, setChannel] = useState<PreferenceChannel>('email');
  const [person, setPerson] = useState<string | null>(null);
  const lookup = useSchemaForm(lookupSchema, { defaultValues: { email: '' }, onSubmit: ({ email }) => setPerson(email) });
  const [recording, setRecording] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);
  const summary = useApi<PreferenceSummary>(preferenceSummaryPath(org.slug, days, channel));
  const s = summary.data;

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description={module.description}
        actions={(
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <ToggleButtonGroup size="small" exclusive value={channel} onChange={(_, v: PreferenceChannel | null) => v && setChannel(v)} aria-label="Channel">
              <ToggleButton value="email">Email</ToggleButton>
              <ToggleButton value="whatsapp">WhatsApp</ToggleButton>
              <ToggleButton value="sms">SMS</ToggleButton>
            </ToggleButtonGroup>
            <DaysPicker value={days} options={[30, 90, 365]} onChange={setDays} />
            <Button variant="contained" onClick={() => setRecording(true)}>Record a change</Button>
          </Stack>
        )}
      />
      {summary.error && <Problem error={summary.error} retry={summary.reload} />}
      {summary.loading && !s && <Loading />}
      {s && (
        <>
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
            <Stat label="People opted out now" value={count(s.people_opted_out)} hint="Of at least one category" />
            <Stat label="Opted out of everything" value={count(s.people_opted_out_all)} hint="Every category that can be switched off" />
            <Stat label="Opt-outs" value={count(s.opt_outs)} hint={`In the last ${s.range_days} days`} />
            <Stat label="Opt-ins" value={count(s.opt_ins)} hint={`In the last ${s.range_days} days`} />
          </Box>
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '2fr 1fr' }, gap: 1.5 }}>
            <Card title="By category">
              <ScrollBox label="By category">
                <Table size="small" aria-label="By category">
                  <TableHead>
                    <TableRow>
                      <TableCell>Category</TableCell>
                      <TableCell align="right">Opted out now</TableCell>
                      <TableCell align="right">Opt-outs</TableCell>
                      <TableCell align="right">Opt-ins</TableCell>
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {s.by_category.map((r) => (
                      <TableRow key={r.category}>
                        <TableCell>{categoryLabel(r.category)}</TableCell>
                        <TableCell align="right">{count(r.opted_out_now)}</TableCell>
                        <TableCell align="right">{count(r.opt_outs)}</TableCell>
                        <TableCell align="right">{count(r.opt_ins)}</TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>
            </Card>
            <Card title="Where changes came from">
              {s.by_source.length ? <BucketBars items={s.by_source} label="Where changes came from" name={(k) => ORIGINS[k] ?? k} /> : <Empty>No change in this period.</Empty>}
            </Card>
          </Box>
        </>
      )}
      <Card title="One person">
        <Form form={lookup} spacing={0} sx={{ mb: 1 }}>
          <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
            <FormText name="email" label="Email" size="small" fullWidth={false} sx={{ minWidth: 260 }} />
            <FormSubmit variant="outlined" color="primary">Look up</FormSubmit>
          </Stack>
        </Form>
        {person ? <Person key={`${person}/${channel}/${reloadKey}`} org={org.slug} email={person} channel={channel} /> : <Empty>Look someone up to see what they receive today.</Empty>}
      </Card>
      <LogView
        module={module}
        pinned={{ channel }}
        filters={['category', 'origin', 'reason']}
        columns={['email', 'category', 'subscribed', 'origin', 'reason', 'trigger']}
        reloadKey={reloadKey}
        empty="No preference change yet."
      />
      {recording && (
        <ChangeDialog
          org={org.slug}
          channel={channel}
          initialEmail={person ?? ''}
          onClose={() => setRecording(false)}
          onSaved={() => { setRecording(false); setReloadKey((k) => k + 1); summary.reload(); }}
        />
      )}
    </Stack>
  );
}
