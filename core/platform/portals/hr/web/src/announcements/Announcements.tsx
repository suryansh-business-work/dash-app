/** Announcements for everyone, one department or chosen people: written, changed, pinned and taken down here, read on the Employee portal. */
import {
  dates, DataTable, FormAutocomplete, FormDate, FormDialog, formatDate, FormSelect, FormSwitch, FormText, notifySuccess, rules, SectionHeader, StatusChip, useApi, useConfirm, useSchemaForm, y, type DataColumn, type Tone, t,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { hrApi, hrDelete, hrPost, hrPut, text, type Rec } from '../api.ts';
import { Loaded, NoAccess, peopleOptions, Row, useHr, More } from '../common.tsx';
import { useEmployees } from '../people/fields.tsx';

export type Announcement = {
  id: string; title: string; body: string; category: string; audience: string; department: string; employees: string[]; pinned: boolean;
  publishDate: string; expiresOn: string; status: string; version: number; editedBy: string; editedAt: string;
};

const ABOUT = [{ value: 'general', label: 'General' }, { value: 'reminder', label: 'Reminder' }, { value: 'event', label: 'Event' }, { value: 'policy', label: 'Policy' }, { value: 'urgent', label: 'Urgent' }];
const AUDIENCES = [{ value: 'all', label: 'Everyone' }, { value: 'department', label: 'One department' }, { value: 'people', label: 'Chosen people' }];
const STATES = [{ value: 'published', label: 'Published' }, { value: 'draft', label: 'Draft' }];

export const announcementSchema = y.object({
  title: rules.text(200).required('Give it a title.'),
  body: rules.text(5000).required('Write the message.'),
  category: y.string().required(),
  audience: y.string().required(),
  department: y.string().default('').when('audience', ([audience], s) => (audience === 'department' ? s.required('Choose the department.') : s.transform(() => ''))),
  employees: y.array().of(y.string().required()).required().when('audience', ([audience], s) => (audience === 'people' ? s.min(1, 'Choose at least one person.') : s.transform(() => []))),
  pinned: y.boolean().default(false),
  publishDate: rules.day(),
  expiresOn: rules.day().test('after', 'The last day cannot be before the first one.', (end, { parent }) => !end || !parent.publishDate || end >= parent.publishDate),
  status: y.string().required(),
});

const EMPTY = { title: '', body: '', category: 'general', audience: 'all', department: '', employees: [] as string[], pinned: false, publishDate: '', expiresOn: '', status: 'published' };

/** How an announcement stands today: only a published one inside its days is seen. */
export function standing(a: Announcement, today: string): { label: string; tone: Tone } {
  if (a.status !== 'published') return { label: 'Draft', tone: 'neutral' };
  if (a.publishDate > today) return { label: `From ${formatDate(a.publishDate)}`, tone: 'info' };
  return a.expiresOn && a.expiresOn < today ? { label: 'Over', tone: 'neutral' } : { label: 'Out now', tone: 'good' };
}

function Editor({ org, staff, item, onClose, onDone }: Readonly<{ org: string; staff: Rec[]; item: Announcement | null; onClose: () => void; onDone: () => void }>) {
  const confirm = useConfirm();
  // Whoever it was for before stays a choice, also after they left.
  const people = staff.filter((p) => p.values.status !== 'exited' || item?.employees.includes(p.id));
  const departments = [...new Set([...people.map((p) => text(p, 'department')), item?.department ?? ''])].filter(Boolean).sort((a, b) => a.localeCompare(b));
  const form = useSchemaForm(announcementSchema, {
    defaultValues: item ?? EMPTY,
    onSubmit: async (values) => {
      if (item) await hrPut(org, `announcements/${item.id}`, { ...values, version: item.version });
      else await hrPost(org, 'announcements', values);
      notifySuccess(values.status === 'published' ? 'Published on the Employee portal.' : 'Saved as a draft.');
      onDone();
    },
  });
  const audience = form.watch('audience');
  const remove = async () => {
    const sure = await confirm({ title: 'Delete this announcement?', message: 'It goes from the Employee portal at once and cannot be brought back.', confirmLabel: 'Delete' });
    if (!sure) return;
    await hrDelete(org, `announcements/${item!.id}`);
    onDone();
  };
  return (
    <FormDialog title={item ? 'Edit the announcement' : 'New announcement'} submitLabel="Save" busyLabel="Saving…" maxWidth="md" form={form} onClose={onClose}>
      <FormText name="title" label="Title" required />
      <FormText name="body" label="Message" required multiline minRows={4} />
      <FormSelect name="audience" label="Who sees it" options={AUDIENCES} />
      {audience === 'department' && <FormSelect name="department" label="Department" required options={departments.map((d) => ({ value: d, label: d }))} />}
      {audience === 'people' && <FormAutocomplete name="employees" label="People" required multiple options={peopleOptions(people)} />}
      <FormSelect name="status" label="Status" options={STATES} />
      <More title={t('Timing and display')}>
        <FormSelect name="category" label="About" options={ABOUT} />
        <Row>
          <FormDate name="publishDate" label="First day" hint="Leave it empty to show it today." />
          <FormDate name="expiresOn" label="Last day" hint="Leave it empty to show it until you take it down." />
        </Row>
        <FormSwitch name="pinned" label="Keep it at the top" />
      </More>
      <Typography variant="body2" color="text.secondary">People are told once, on the first day. A later change is shown to them without telling them again.</Typography>
      {item && <Button color="error" onClick={() => void remove()} sx={{ alignSelf: 'flex-start' }}>Delete</Button>}
    </FormDialog>
  );
}

const audienceText = (a: Announcement) => {
  if (a.audience === 'department') return a.department;
  return a.audience === 'people' ? `${a.employees.length} ${a.employees.length === 1 ? 'person' : 'people'}` : 'Everyone';
};

export function Announcements({ title }: Readonly<{ title: string }>) {
  const { org, canAct } = useHr();
  const staff = useEmployees(org, canAct);
  const state = useApi<{ items: Announcement[] }>(canAct ? hrApi(org, 'announcements') : null);
  const [open, setOpen] = useState<Announcement | 'new' | null>(null);
  const today = dates.todayKey();
  const columns: DataColumn<Announcement>[] = [
    { field: 'title', header: 'Title', hideable: false },
    { field: 'audience', header: 'Who sees it', type: 'enum', options: AUDIENCES, render: audienceText },
    { field: 'category', header: 'About', type: 'enum', options: ABOUT },
    { field: 'status', header: 'Status', type: 'enum', options: STATES, render: (a) => <StatusChip {...standing(a, today)} /> },
    { field: 'publishDate', header: 'First day', type: 'date', render: (a) => a.publishDate && formatDate(a.publishDate) },
    { field: 'expiresOn', header: 'Last day', type: 'date', render: (a) => a.expiresOn && formatDate(a.expiresOn) },
    { field: 'editedBy', header: 'Changed by', hidden: true },
  ];
  const close = () => setOpen(null);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description={canAct ? 'News that stays on the Employee portal for everyone, one department or chosen people.' : undefined}
        actions={canAct && <Button variant="contained" color="inherit" onClick={() => setOpen('new')}>New announcement</Button>}
      />
      {canAct ? (
        <Loaded state={state}>
          {({ items }) => <DataTable tableId="hr-announcements" ariaLabel="Announcements" columns={columns} rows={items} getRowId={(a) => a.id} rowLabel={(a) => a.title} onRowClick={setOpen} savedViews={false} emptyText="No announcements yet." />}
        </Loaded>
      ) : <NoAccess />}
      {open && <Editor key={open === 'new' ? 'new' : open.id} org={org} staff={staff} item={open === 'new' ? null : open} onClose={close} onDone={() => { close(); state.reload(); }} />}
    </Stack>
  );
}
