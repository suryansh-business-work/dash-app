import {
  Card, type DataColumn, DataTable, errorMessage, Form, FormDateTime, FormDialog, FormSelect, FormSubmit, FormSwitch, FormText, notifyError, notifySuccess, request, rules as fields, SectionHeader, StatusChip, type Tone, useApi, useConfirm, usePortal, useSchemaForm, useWatch, UrlTabs, y, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { analyticsApi, type RulesAnswer, type TrackingRule, type TrackingVerdict } from './api.ts';
import { when } from './format.ts';
import { PlanFile, PlanHistory } from './PlanHistory.tsx';
import { useRight } from './rights.ts';
import { halves, Loaded } from './Shared.tsx';

const PLATFORMS = [['web', 'Website'], ['mweb', 'Website on a phone'], ['ios', 'iPhone and iPad app'], ['android', 'Android app'], ['desktop', 'Desktop app'], ['server', 'Server']].map(([value, label]) => ({ value: value!, label: label! }));

type Scope = TrackingRule['scope'];
/** What a rule can be about: its name, and how to write which one. */
const SCOPES: Record<Scope, { label: string; hint: string }> = {
  everyone: { label: 'Everyone', hint: '' },
  platform: { label: 'A platform', hint: '' },
  version: { label: 'An app version', hint: 'Like 1.4.2, or 1.4.* for all of them, or <2.0 for older ones.' },
  person: { label: 'One person', hint: 'Their id as your app sends it, or d: and the device id of somebody never signed in.' },
  screen: { label: 'A screen', hint: 'Its name. End it with * for every screen that starts so, like Checkout*.' },
  page: { label: 'A page', hint: 'Its path, like /admin. Everything under it goes along.' },
  event: { label: 'An event', hint: 'Its name, like scroll.' },
  element: { label: 'A button or link', hint: 'Its id or its label.' },
};
const ACTIONS: Record<TrackingRule['action'], string> = { 'leave-out': 'Leave out', sample: 'Track only a part', track: 'Track in full' };
const STATES: Record<TrackingRule['state'], [string, Tone]> = { active: ['Active', 'good'], waiting: ['Starts later', 'info'], ended: ['Ended', 'neutral'], off: ['Switched off', 'neutral'] };

/** What can be done with what: one person is not a sample, and only people are tracked in full. */
export const actionsFor = (scope: string): Array<TrackingRule['action']> => {
  if (scope === 'person') return ['leave-out', 'track'];
  return ['platform', 'version'].includes(scope) ? ['leave-out', 'sample', 'track'] : ['leave-out', 'sample'];
};

const platformName = (key: string) => PLATFORMS.find((p) => p.value === key)?.label ?? key;

export function aboutOf(rule: TrackingRule): string {
  if (rule.scope === 'everyone') return 'Everyone';
  return rule.scope === 'platform' ? platformName(rule.match) : rule.match;
}

/** "2026-12-12T10:00:00Z" as the form writes it, in the viewer's own time, and back. */
export const toLocal = (iso: string | null) => {
  if (!iso) return '';
  const at = new Date(iso);
  return new Date(at.getTime() - at.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
};
export const toInstant = (local: string) => (local ? new Date(local).toISOString() : null);

const schema = y.object({
  scope: y.string().defined(),
  match: y.string().trim().defined().when('scope', { is: 'everyone', otherwise: (s) => s.required('Say which one') }),
  platform: y.string().defined(),
  action: y.string().defined(),
  percent: y.string().defined().when('action', { is: 'sample', then: (s) => s.matches(/^[1-9]\d?$/, 'Use 1 to 99 percent.') }),
  enabled: y.boolean().defined(),
  startsAt: y.string().defined(),
  endsAt: y.string().defined().when(['scope', 'action'], { is: (scope: string, action: string) => scope === 'person' && action === 'track', then: (s) => s.required('Following one person ends within 30 days') }),
  reason: fields.text(300).required('Say why').min(3, 'Say why'),
});

function RuleDialog({ rule, onClose, onSaved }: Readonly<{ rule: TrackingRule | null; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(schema, {
    defaultValues: {
      scope: rule?.scope ?? 'event', match: rule?.match ?? '', platform: rule?.platform ?? '', action: rule?.action ?? 'leave-out', percent: rule?.percent ? String(rule.percent) : '50',
      enabled: rule?.enabled ?? true, startsAt: toLocal(rule?.startsAt ?? null), endsAt: toLocal(rule?.endsAt ?? null), reason: rule?.reason ?? '',
    },
    onSubmit: async ({ percent, startsAt, endsAt, ...v }) => {
      const body = { ...v, percent: v.action === 'sample' ? Number(percent) : null, startsAt: toInstant(startsAt), endsAt: toInstant(endsAt) };
      await request(analyticsApi(org.slug, rule ? `rules/${rule.id}` : 'rules'), { method: rule ? 'PUT' : 'POST', body });
      notifySuccess('Rule saved. It holds for events from now on.');
      onClose();
      onSaved();
    },
  });
  const [scope, action] = useWatch({ control: form.control, name: ['scope', 'action'] }) as [Scope, string];
  const needsEnd = scope === 'person' && action === 'track';
  const period = (
    <Box sx={halves}>
      <FormDateTime name="startsAt" label="From" hint="Empty: at once." />
      <FormDateTime name="endsAt" label="Until" hint={needsEnd ? 'At most 30 days.' : 'Empty: until you change it.'} />
    </Box>
  );
  return (
    <FormDialog
      title={rule ? 'Change the rule' : 'New rule'}
      description="What a rule leaves out is never stored, so it cannot be brought back later."
      submitLabel="Save rule"
      form={form}
      onClose={onClose}
    >
      <FormSelect
        name="scope" label="About" options={Object.entries(SCOPES).map(([value, s]) => ({ value, label: s.label }))}
        onChange={(next) => {
          const allowed: string[] = actionsFor(next);
          if (!allowed.includes(form.getValues('action'))) form.setValue('action', 'leave-out');
          form.setValue('match', '');
        }}
      />
      {scope === 'platform' && <FormSelect name="match" label="Platform" options={PLATFORMS} />}
      {!['everyone', 'platform'].includes(scope) && <FormText name="match" label="Which one" hint={SCOPES[scope].hint} />}
      <FormSelect name="action" label="What happens" options={actionsFor(scope).map((value) => ({ value, label: ACTIONS[value] }))} />
      {action === 'sample' && <FormText name="percent" label="Part of the visitors (%)" slotProps={{ htmlInput: { inputMode: 'numeric' } }} />}
      <FormText name="reason" label="Why" hint="Others read it in the history." />
      <FormSwitch name="enabled" label="Switched on" />
      {needsEnd && period}
      <MoreFields title={t('Where and when')} defaultExpanded={Boolean(rule?.platform || rule?.startsAt || rule?.endsAt)}>
        <Stack spacing={2}>
          {!['everyone', 'platform'].includes(scope) && <FormSelect name="platform" label="On" none="Every platform" options={PLATFORMS} />}
          {!needsEnd && period}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

const until = (r: TrackingRule) => (r.endsAt ? when(r.endsAt) : 'No end');

function Rules() {
  const { org } = usePortal();
  const confirm = useConfirm();
  const state = useApi<RulesAnswer>(analyticsApi(org.slug, 'rules'));
  const [open, setOpen] = useState<TrackingRule | 'new' | null>(null);
  const { reload } = state;
  const columns = useMemo<Array<DataColumn<TrackingRule>>>(() => {
    const remove = async (r: TrackingRule) => {
      if (!(await confirm({ title: 'Delete this rule?', message: 'What it left out is tracked again from now on. The history keeps the rule.', confirmLabel: 'Delete', destructive: true }))) return;
      try {
        await request(analyticsApi(org.slug, `rules/${r.id}`), { method: 'DELETE' });
        notifySuccess('Rule deleted.');
      } catch (error) {
        notifyError(errorMessage(error));
      }
      reload();
    };
    return [
      { field: 'about', header: 'About', value: aboutOf, render: (r) => <>{aboutOf(r)}<Typography variant="caption" component="div" color="text.secondary">{SCOPES[r.scope].label}{r.platform && ` · ${platformName(r.platform)}`}</Typography></> },
      { field: 'action', header: 'What happens', value: (r) => (r.action === 'sample' ? `${r.percent}% of the visitors` : ACTIONS[r.action]) },
      { field: 'state', header: 'State', value: (r) => STATES[r.state][0], render: (r) => <StatusChip label={STATES[r.state][0]} tone={STATES[r.state][1]} /> },
      { field: 'until', header: 'Until', value: until },
      { field: 'reason', header: 'Why', value: (r) => r.reason, render: (r) => <>{r.reason}<Typography variant="caption" component="div" color="text.secondary">{r.updatedBy}</Typography></> },
      {
        field: 'do', header: '', sortable: false, filterable: false, hideable: false, exportable: false,
        render: (r) => (
          <Stack direction="row" spacing={0.5} sx={{ justifyContent: 'flex-end' }}>
            <Button size="small" color="inherit" aria-label={`Change ${aboutOf(r)}`} onClick={() => setOpen(r)}>Change</Button>
            <Button size="small" color="error" aria-label={`Delete ${aboutOf(r)}`} onClick={() => void remove(r)}>Delete</Button>
          </Stack>
        ),
      },
    ];
  }, [confirm, org.slug, reload]);
  return (
    <Loaded state={state}>
      {(d) => (
        <>
          <DataTable
            tableId="analytics-rules" ariaLabel="Tracking rules" columns={columns} rows={d.rules} getRowId={(r) => r.id} rowLabel={aboutOf} savedViews={false} exportFormats={[]}
            emptyText="No rules: everybody and everything is tracked as the settings say."
            toolbarActions={<Button variant="contained" onClick={() => setOpen('new')}>New rule</Button>}
          />
          {open && <RuleDialog rule={open === 'new' ? null : open} onClose={() => setOpen(null)} onSaved={reload} />}
        </>
      )}
    </Loaded>
  );
}

const askSchema = y.object({ platform: y.string().defined(), version: y.string().trim().defined(), person: y.string().trim().defined(), screen: y.string().trim().defined(), page: y.string().trim().defined(), event: y.string().trim().defined() });

/** Asks the server what it would do with an event, and by which rules. */
function WhatHolds() {
  const { org } = usePortal();
  const [found, setFound] = useState<TrackingVerdict | null>(null);
  const form = useSchemaForm(askSchema, {
    defaultValues: { platform: '', version: '', person: '', screen: '', page: '', event: '' },
    onSubmit: async (v) => setFound(await request<TrackingVerdict>(`${analyticsApi(org.slug, 'rules/effective')}?${new URLSearchParams(v).toString()}`)),
  });
  return (
    <Card title="What is tracked, and why">
      <Stack spacing={2}>
        <Typography variant="body2" color="text.secondary">Fill in what you know. A narrower rule overrides a wider one: a person over a version, a version over a platform. What is left out by name is always left out.</Typography>
        <Form form={form}>
          <Box sx={halves}>
            <FormSelect name="platform" label="Platform" none="Not said" options={PLATFORMS} />
            <FormText name="version" label="App version" />
            <FormText name="person" label="Person’s id" />
            <FormText name="event" label="Event" />
            <FormText name="screen" label="Screen" />
            <FormText name="page" label="Page" hint="Like /shop/cart." />
          </Box>
          <FormSubmit sx={{ alignSelf: 'flex-start' }}>Check</FormSubmit>
        </Form>
        {found && (
          <Alert severity={found.tracked ? 'success' : 'warning'}>
            <Typography variant="body2"><strong>{verdictLine(found)}</strong></Typography>
            <Box component="ul" sx={{ m: 0, pl: 2.5 }}>
              {found.because.map((line) => <Typography key={line} component="li" variant="body2">{line}</Typography>)}
            </Box>
            {found.because.length === 0 && <Typography variant="body2">No rule is about it.</Typography>}
          </Alert>
        )}
      </Stack>
    </Card>
  );
}

export const verdictLine = (v: TrackingVerdict) => {
  if (!v.tracked) return 'Not tracked.';
  return v.percent === 100 ? 'Tracked.' : `Tracked for ${v.percent}% of the visitors.`;
};

/** Who is tracked and what not, for as long as it is needed, with every change there was. */
export function TrackingRules({ title }: Readonly<{ title: string }>) {
  const may = useRight('settings');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Exceptions to the tracking settings: for one platform, version, person, screen, page, event or button, for as long as you need them." />
      {may ? (
        <UrlTabs
          label="Tracking rules"
          items={[
            { value: 'rules', label: 'Rules', content: <Rules /> },
            { value: 'check', label: 'Check', content: <WhatHolds /> },
            { value: 'history', label: 'History', content: <PlanHistory /> },
            { value: 'copy', label: 'Copy and reset', content: <PlanFile /> },
          ]}
        />
      ) : (
        <Alert severity="info">Only owners, admins and people they gave access to can see and change the tracking rules.</Alert>
      )}
    </Stack>
  );
}
