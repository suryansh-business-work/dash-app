/**
 * Companies, contacts and deals: the list at `/o/:org/{section}` and each one's own page under it, with its details,
 * what is linked to it, the activities on it and one timeline of everything.
 */
import {
  ActionButton, Card, DetailHero, DetailPage, displayValue, errorMessage, formatMoney, KeyValues, ModuleSection, notifyError, notifySuccess, recordApi,
  RecordDialog, request, Rows, sectionPath, StatTile, StatusChip, useApi, usePortal, type Column, type Module, type PortalRecord, type Tone,
} from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import CallOutlined from '@mui/icons-material/CallOutlined';
import EditOutlined from '@mui/icons-material/EditOutlined';
import EmailOutlined from '@mui/icons-material/EmailOutlined';
import Button from '@mui/material/Button';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import { useState, type ComponentType } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { str } from '../api.ts';
import { SmsButton } from '../shared/Sms.tsx';
import { FindEmailsButton } from '../shared/FindEmails.tsx';
import { GoogleRatingButton } from '../shared/GoogleRating.tsx';
import { salesPagePath, type SalesModule, type SalesPageAnswer } from './api.ts';
import { BusinessCards } from './Business.tsx';
import { RecordingDialog } from './RecordingDialog.tsx';
import { Timeline } from './Timeline.tsx';

const TONE: Record<string, Tone> = { won: 'good', client: 'good', done: 'good', lost: 'bad', former: 'neutral', proposal: 'info', negotiation: 'info', open: 'warn' };
/** The link field of an activity, contact or deal that points at a record of the module. */
const LINK: Record<SalesModule, string> = { companies: 'account', contacts: 'person', deals: 'deal' };
const STATUS: Record<SalesModule, string> = { companies: 'status', contacts: 'type', deals: 'stage' };
const NEW = [['note', 'Note'], ['task', 'Task'], ['call', 'Call'], ['meeting', 'Meeting']] as const;

type Form = { module: Module; record: PortalRecord | null; start?: Pick<PortalRecord, 'values' | 'refs'> };

function useModule(id: string): Module {
  const { definition } = usePortal();
  return definition.modules.find((m) => m.id === id)!;
}

/** A value of a record in words: the title of a link, the label of a choice. */
const shown = (module: Module, r: PortalRecord, key: string) => {
  const field = module.fields.find((f) => f.key === key)!;
  return field.type === 'ref' ? r.refs?.[key]?.title ?? '' : displayValue(field, r.values[key]);
};

function Chosen({ module, record, field }: Readonly<{ module: Module; record: PortalRecord; field: string }>) {
  return <StatusChip label={shown(module, record, field)} tone={TONE[str(record.values[field])] ?? 'neutral'} />;
}

function RecordView({ module: id, recordId }: Readonly<{ module: SalesModule; recordId: string }>) {
  const { org, session } = usePortal();
  const navigate = useNavigate();
  const page = useApi<SalesPageAnswer>(salesPagePath(org.slug, id, recordId));
  const module = useModule(id);
  const [activities, contacts, deals] = [useModule('activities'), useModule('contacts'), useModule('deals')];
  const [form, setForm] = useState<Form | null>(null);
  const [recording, setRecording] = useState(false);
  const [adding, setAdding] = useState<HTMLElement | null>(null);
  const go = (section: string, one: string) => navigate(`${sectionPath(org.slug, section)}/${one}`);
  const p = page.data;
  const r = p?.record;
  const v = r?.values ?? {};
  const name = str(v.name);
  const link = { [LINK[id]]: { id: recordId, title: name, deleted: false } };

  const add = (kind: string, more: PortalRecord['values'] = {}) => {
    setAdding(null);
    setForm({ module: activities, record: null, start: { values: { [LINK[id]]: recordId, kind, assignedTo: session.user.email, ...more }, refs: link } });
  };
  /** A new contact of the company, or a new deal with the company or contact (and the company the contact is at). */
  const start = (at: Module) => setForm({
    module: at, record: null,
    start: { values: { [LINK[id]]: recordId, ...(id === 'contacts' && v.account ? { account: v.account } : {}) }, refs: { ...link, ...r!.refs } },
  });
  const tick = async (a: PortalRecord) => {
    const status = a.values.status === 'done' ? 'open' : 'done';
    try {
      await request(recordApi(org.slug, 'activities', a.id), { method: 'PUT', body: { version: a.version, values: { ...a.values, status } } });
      page.reload();
    } catch (problem) {
      notifyError(errorMessage(problem));
    }
  };

  const contactColumns: Column<PortalRecord>[] = [
    { label: 'Name', cell: (c) => str(c.values.name) }, { label: 'Job title', cell: (c) => str(c.values.jobTitle) },
    { label: 'Email', cell: (c) => str(c.values.email) }, { label: 'Phone', cell: (c) => str(c.values.phone) },
  ];
  const dealColumns: Column<PortalRecord>[] = [
    { label: 'Deal', cell: (d) => str(d.values.name) }, { label: 'Stage', cell: (d) => <Chosen module={deals} record={d} field="stage" /> },
    { label: 'Expected close', cell: (d) => shown(deals, d, 'expectedClose') }, { label: 'Value', cell: (d) => formatMoney(Number(d.values.value ?? 0)), end: true },
  ];
  const activityColumns: Column<PortalRecord>[] = [
    { label: 'What', cell: (a) => str(a.values.title) }, { label: 'Kind', cell: (a) => shown(activities, a, 'kind') },
    { label: 'When', cell: (a) => shown(activities, a, 'dueAt') }, { label: 'Owner', cell: (a) => str(a.values.assignedTo) },
    {
      label: 'Status',
      cell: (a) => (a.values.kind === 'note' ? null : (
        <Button size="small" onClick={(e) => { e.stopPropagation(); void tick(a); }}>{a.values.status === 'done' ? 'Done' : 'Mark done'}</Button>
      )),
    },
  ];

  const tabs = p ? [
    { value: 'timeline', label: 'Timeline', count: p.totals.timeline, content: <Timeline lines={p.timeline} total={p.totals.timeline} /> },
    {
      value: 'details', label: 'Details',
      content: <Card title="Details"><KeyValues items={module.fields.map((f) => [f.label, shown(module, p.record, f.key) || '—'])} /></Card>,
    },
    ...(id === 'companies' ? [{
      value: 'contacts', label: 'Contacts', count: p.contacts.length,
      content: (
        <Card title="Contacts" action={<Button startIcon={<Add />} onClick={() => start(contacts)}>New contact</Button>}>
          <Rows label="Contacts" empty="No contacts at this company yet." rows={p.contacts} id={(c) => c.id} onOpen={(c) => go('contacts', c.id)} columns={contactColumns} />
        </Card>
      ),
    }] : []),
    ...(id === 'deals' ? [] : [{
      value: 'deals', label: 'Deals', count: p.deals.length,
      content: (
        <Card title="Deals" action={<Button startIcon={<Add />} onClick={() => start(deals)}>New deal</Button>}>
          <Rows label="Deals" empty="No deals yet." rows={p.deals} id={(d) => d.id} onOpen={(d) => go('deals', d.id)} columns={dealColumns} />
        </Card>
      ),
    }]),
    ...(p.business.length > 0 ? [{ value: 'business', label: 'Invoices and projects', count: p.business.length, content: <BusinessCards all={p.business} /> }] : []),
    {
      value: 'activities', label: 'Activities', count: p.activities.length,
      content: (
        <Card title="Activities">
          <Rows label="Activities" empty="No notes, tasks, calls or meetings yet." rows={p.activities} id={(a) => a.id} onOpen={(a) => setForm({ module: activities, record: a })} columns={activityColumns} />
        </Card>
      ),
    },
    {
      value: 'leads', label: 'Leads', count: p.leads.length,
      content: (
        <Card title="Leads">
          <Rows label="Leads" empty="No lead belongs to them." rows={p.leads} id={(l) => l.id} onOpen={(l) => go('leads', l.id)} columns={[{ label: 'Lead', cell: (l) => l.name }, { label: 'Status', cell: (l) => l.stage }]} />
        </Card>
      ),
    },
  ] : [];

  const account = r?.refs?.account;
  const person = r?.refs?.person;
  const phone = str(v.phone);
  const email = str(v.email);
  return (
    <>
      <DetailPage
        backTo={sectionPath(org.slug, id)}
        backLabel={`Back to ${module.name.toLowerCase()}`}
        loading={page.loading && !p}
        error={p ? null : page.error}
        onRetry={page.reload}
        tabs={tabs}
        tabsLabel={`${module.singular} sections`}
        defaultTab="timeline"
        hero={r && p && (
          <DetailHero
            title={name}
            subtitle={[str(v.jobTitle), str(v.industry), str(v.city)].filter(Boolean).join(' · ') || undefined}
            tags={Array.isArray(v.tags) ? v.tags.map(String) : []}
            chips={(
              <>
                <Chosen module={module} record={r} field={STATUS[id]} />
                {account?.title && <Button size="small" onClick={() => go('companies', account.id)}>{account.title}</Button>}
                {person?.title && <Button size="small" onClick={() => go('contacts', person.id)}>{person.title}</Button>}
              </>
            )}
            actions={(
              <>
                {id !== 'deals' && (
                  <>
                    <Button component="a" href={`tel:${phone}`} disabled={!phone} color="inherit" variant="outlined" startIcon={<CallOutlined />}>Call</Button>
                    <Button component="a" href={`mailto:${email}`} disabled={!email} color="inherit" variant="outlined" startIcon={<EmailOutlined />}>Email</Button>
                  </>
                )}
                {id === 'contacts' && <SmsButton module="contacts" id={recordId} name={name} numbers={phone ? [phone] : []} onSent={page.reload} />}
                {id === 'companies' && str(v.website) && <FindEmailsButton module="companies" id={recordId} onKept={page.reload} />}
                {id === 'companies' && <GoogleRatingButton id={recordId} onKept={page.reload} />}
                <Button color="inherit" variant="outlined" startIcon={<Add />} aria-haspopup="menu" onClick={(e) => setAdding(e.currentTarget)}>Add</Button>
                <ActionButton label="Edit" icon={<EditOutlined />} variant="contained" onClick={() => setForm({ module, record: r })} />
              </>
            )}
            stats={id === 'deals' ? (
              <>
                <StatTile label="Value" value={formatMoney(Number(v.value ?? 0))} hint={v.probability == null ? undefined : `${String(v.probability)} % likely`} />
                <StatTile label="Expected close" value={shown(module, r, 'expectedClose')} />
                <StatTile label="Owner" value={str(v.owner) || '—'} />
              </>
            ) : (
              <>
                <StatTile label="Open deals" value={formatMoney(p.totals.open)} />
                <StatTile label="Won" value={formatMoney(p.totals.won)} />
                {p.totals.owed > 0 && <StatTile label="Owed" value={formatMoney(p.totals.owed)} hint="On invoices that are not paid yet" />}
                {id === 'companies' && <StatTile label="Contacts" value={p.contacts.length} />}
              </>
            )}
          />
        )}
      />
      <Menu open={!!adding} anchorEl={adding} onClose={() => setAdding(null)}>
        {NEW.map(([kind, label]) => <MenuItem key={kind} onClick={() => add(kind)}>{label}</MenuItem>)}
        <MenuItem onClick={() => { setAdding(null); setRecording(true); }}>Recording</MenuItem>
      </Menu>
      {recording && (
        <RecordingDialog
          onClose={() => setRecording(false)}
          onReady={(what, file) => {
            setRecording(false);
            add('note', { title: what === 'voice' ? 'Voice recording' : 'Video recording', files: [file] });
          }}
        />
      )}
      {form && (
        <RecordDialog
          org={org.slug} apps={session.apps} {...form} onClose={() => setForm(null)}
          onSaved={(saved) => {
            setForm(null);
            notifySuccess(`Saved “${str(saved.values[form.module.titleField])}”.`);
            page.reload();
          }}
        />
      )}
    </>
  );
}

/** The section of a module: its list, or the page of the record in the address. */
export function salesPage(id: SalesModule): ComponentType<{ title: string }> {
  return function SalesPage({ title }: Readonly<{ title: string }>) {
    const { org } = usePortal();
    const module = useModule(id);
    const navigate = useNavigate();
    const base = sectionPath(org.slug, id);
    const one = decodeURIComponent(useLocation().pathname.slice(base.length).split('/').find(Boolean) ?? '');
    return (
      <Stack>
        {one ? <RecordView key={one} module={id} recordId={one} /> : <ModuleSection module={module} title={title} level={1} onOpen={(r) => navigate(`${base}/${r.id}`)} />}
      </Stack>
    );
  };
}
