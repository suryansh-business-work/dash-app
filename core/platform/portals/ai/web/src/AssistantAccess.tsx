/** Who may use the assistant, how often, and which tools it has for them: by role and for one person. */
import { Card, FormDateTime, FormDialog, FormSelect, FormText, SectionHeader, StatusChip, UrlTabs, useApi, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { assistantPath, liftSuspension, savePerson, saveSettings, type PersonRow, type SettingsView, type ToolRow } from './assistantApi.ts';
import { choices, SEVERAL, toLocal } from './assistantParts.tsx';
import { personSchema } from './assistantSchemas.ts';
import { SettingsCard, type PartProps, type SettingField } from './assistantSettingsForm.tsx';
import { AdminsOnly, Columns, count, Loaded, Rows, useAct, useIsAdmin, when, type Col, DECIMAL } from './common.tsx';

type Role = 'managers' | 'members';
const roleFields = (role: Role): SettingField[] => [
  [`${role}.enabled`, 'May use the assistant'],
  [`${role}.changes`, 'May have changes proposed'],
  [`${role}.perMinute`, 'Questions per minute', '1 to 120.'],
  [`${role}.perDay`, 'Questions per day', '1 to 10000.'],
  [`${role}.instructions`, 'How it should answer them', 'Only for this role, after the general words.', 3],
];

/** A tool with a switch per role; what a role may never use has none. */
function Tools({ view, reload }: PartProps) {
  const { org } = usePortal();
  const act = useAct();
  const turn = async (role: Role, id: string, on: boolean) => {
    const others = view.settings[role].blocked.filter((t) => t !== id);
    if (await act(() => saveSettings(org.slug, { [role]: { blocked: on ? others : [...others, id] } }, view.settings.version), 'Saved.')) reload();
  };
  const cell = (role: Role, who: string) => (t: ToolRow) => (role === 'members' && t.managersOnly ? <Typography variant="caption" color="text.secondary">Never</Typography> : (
    <FormControlLabel
      label={<Typography variant="caption">{t[role].on ? 'On' : t[role].why}</Typography>}
      control={<Switch checked={!view.settings[role].blocked.includes(t.id)} onChange={(e) => void turn(role, t.id, e.target.checked)} slotProps={{ input: { 'aria-label': `${t.label} for ${who}` } }} />}
    />
  ));
  const cols: Col<ToolRow>[] = [
    {
      head: 'Tool', maxWidth: 360,
      cell: (t) => <><Typography variant="body2" sx={{ fontWeight: 600 }}>{t.label}</Typography><Typography variant="caption" color="text.secondary">{t.about}</Typography></>,
    },
    { head: 'Kind', cell: (t) => <StatusChip label={t.changes ? 'Proposes a change' : 'Looks up'} tone={t.changes ? 'warn' : 'neutral'} /> },
    { head: 'Owners and admins', cell: cell('managers', 'owners and admins') },
    { head: 'Members', cell: cell('members', 'members') },
  ];
  return (
    <Loaded<{ items: ToolRow[] }> key={view.settings.version} path={assistantPath(org.slug, 'tools')}>
      {({ items }) => <Rows label="Tools" rows={items} cols={cols} id={(t) => t.id} empty="" />}
    </Loaded>
  );
}

const ACCESS: [string, string][] = [['role', 'As the role says'], ['read-only', 'Answers only, no changes'], ['blocked', 'Not at all']];
const NO_RULE = { access: 'role', perMinute: null, perDay: null, instructions: '', note: '', allow: [], block: [], endsAt: null };

function PersonDialog({ person: p, tools, onDone, onClose }: Readonly<{ person: PersonRow; tools: [string, string][]; onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const rule = p.rule ?? NO_RULE;
  const form = useSchemaForm(personSchema, {
    defaultValues: { ...rule, endsAt: toLocal(rule.endsAt) },
    onSubmit: async (body) => {
      await savePerson(org.slug, p.email, body);
      onDone();
    },
  });
  return (
    <FormDialog title={`Rules for ${p.name || p.email}`} maxWidth="md" onClose={onClose} form={form}>
      <FormSelect name="access" label="May use the assistant" options={choices(ACCESS)} />
      <MoreFields title={t('Limits')} defaultExpanded={Boolean(rule.perMinute || rule.perDay || rule.endsAt)}>
        <Stack spacing={2.5}>
          <FormText name="perMinute" label="Questions per minute" hint="Empty: as the role says." slotProps={DECIMAL} />
          <FormText name="perDay" label="Questions per day" hint="Empty: as the role says." slotProps={DECIMAL} />
          <FormDateTime name="endsAt" label="Until" hint="Empty: until somebody changes it." />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Tools')}>
        <Stack spacing={2.5}>
          <FormSelect name="allow" label="Tools on for this person, though off for the role" options={choices(tools)} slotProps={SEVERAL} />
          <FormSelect name="block" label="Tools off for this person" options={choices(tools)} slotProps={SEVERAL} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Notes')} defaultExpanded={Boolean(rule.note || rule.instructions)}>
        <Stack spacing={2.5}>
          <FormText name="note" label="Reason" hint="They read it when they may not use the assistant." />
          <FormText name="instructions" label="How it should answer them" multiline minRows={3} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function PersonStatus({ person: p }: Readonly<{ person: PersonRow }>) {
  if (p.suspended) return <StatusChip label="Suspended" tone="bad" />;
  if (p.shut) return <StatusChip label="Not at all" tone="bad" />;
  return <StatusChip label={p.noChanges ? 'Answers only' : 'Everything'} tone={p.noChanges ? 'warn' : 'good'} />;
}

function PeopleList({ people, reload }: Readonly<{ people: PersonRow[]; reload: () => void }>) {
  const { org } = usePortal();
  const act = useAct();
  const tools = useApi<{ items: ToolRow[] }>(assistantPath(org.slug, 'tools'));
  const [q, setQ] = useState('');
  const [editing, setEditing] = useState<PersonRow | null>(null);
  const lift = async (p: PersonRow) => {
    if (await act(() => liftSuspension(org.slug, p.email), 'They can ask again.')) reload();
  };
  const cols: Col<PersonRow>[] = [
    { head: 'Person', cell: (p) => <>{p.name || p.email}<Typography variant="caption" color="text.secondary" component="div">{p.email}</Typography></> },
    { head: 'Role', cell: (p) => p.role },
    { head: 'May use', cell: (p) => <PersonStatus person={p} /> },
    { head: 'Today', num: true, cell: (p) => `${count(p.today)} of ${count(p.perDay)}` },
    { head: 'Own rules', maxWidth: 260, cell: (p) => (p.rule ? [p.rule.note || 'Yes', p.rule.endsAt && `until ${when(p.rule.endsAt)}`].filter(Boolean).join(', ') : '—') },
    {
      head: '',
      cell: (p) => (
        <Stack direction="row">
          <Button size="small" color="inherit" aria-label={`Change rules of ${p.email}`} disabled={!tools.data} onClick={() => setEditing(p)}>Change rules</Button>
          {p.suspended && <Button size="small" color="inherit" aria-label={`Lift suspension of ${p.email}`} onClick={() => void lift(p)}>Lift suspension</Button>}
        </Stack>
      ),
    },
  ];
  const rows = people.filter((p) => `${p.name} ${p.email}`.toLowerCase().includes(q.trim().toLowerCase()));
  return (
    <Stack spacing={1.5}>
      <TextField label="Search people" value={q} onChange={(e) => setQ(e.target.value)} sx={{ maxWidth: 360 }} />
      <Rows label="People" rows={rows} cols={cols} id={(p) => p.email} empty="Nobody matches." />
      {editing && (
        <PersonDialog
          person={editing} tools={tools.data!.items.map((t): [string, string] => [t.id, t.label])}
          onClose={() => setEditing(null)} onDone={() => { setEditing(null); reload(); }}
        />
      )}
    </Stack>
  );
}

function Roles({ view, reload }: PartProps) {
  return (
    <Columns>
      <SettingsCard title="Owners and admins" view={view} fields={roleFields('managers')} onSaved={reload} />
      <SettingsCard title="Members" view={view} fields={roleFields('members')} onSaved={reload} />
    </Columns>
  );
}

export function AssistantAccess({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The assistant never sees more than the person who asks. Here you can give it less." />
      {useIsAdmin() ? (
        <Loaded<SettingsView> path={assistantPath(org.slug, 'settings')}>
          {(view, reload) => (
            <UrlTabs
              label="Access to the assistant"
              items={[
                { value: 'roles', label: 'Roles', content: <Roles view={view} reload={reload} /> },
                { value: 'tools', label: 'Tools', content: <Card><Tools view={view} reload={reload} /></Card> },
                {
                  value: 'people', label: 'People',
                  content: <Loaded<{ items: PersonRow[] }> path={assistantPath(org.slug, 'people')}>{({ items }, again) => <PeopleList people={items} reload={again} />}</Loaded>,
                },
              ]}
            />
          )}
        </Loaded>
      ) : <AdminsOnly what="who may use the assistant" />}
    </Stack>
  );
}
