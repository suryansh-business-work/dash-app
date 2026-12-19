/** Emails to employees: write one, and see what became of every email HR sent. */
import {
  DataTable, Form, formatDateTime, FormAutocomplete, FormDialog, FormSubmit, FormSwitch, FormText, Card, notifyError, notifySuccess, rules, SectionHeader, StatusChip, useApi, useConfirm, useSchemaForm, y,
  type DataColumn, type InferType, type Tone,
} from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { hrApi, hrPost, text, type Rec } from '../api.ts';
import { Loaded, NoAccess, peopleOptions, someNames, useHr } from '../common.tsx';
import { label, picks } from '../labels.ts';
import { useEmployees } from '../people/fields.tsx';

type Mail = { id: string; employee: string; name: string; to: string; kind: string; subject: string; text: string; status: string; error: string; by: string; at: string; sentAt: string | null };
/** How many emails were handed over, and who was left out and why. */
export type Sent = { queued: number; skipped: Array<{ name: string; why: string }>; failed: Array<{ name: string; why: string }> };

export const MAIL_STATUS: Record<string, string> = { queued: 'On its way', sent: 'Sent', failed: 'Not sent' };
export const MAIL_TONE: Record<string, Tone> = { queued: 'info', sent: 'good', failed: 'bad' };
const KIND: Record<string, string> = { message: 'Message', payslip: 'Payslip', letter: 'Letter', access: 'Sign-in help', code: 'Code' };

/** Says how many emails went out, and names who got none. */
export function tellSent({ queued, skipped, failed }: Sent) {
  if (queued > 0) notifySuccess(`Emails on their way: ${queued}.`);
  const left = [...failed, ...skipped];
  if (left.length > 0) notifyError(`No email for ${someNames(left.map((l) => `${l.name} (${l.why})`), 5)}.`);
  else if (queued === 0) notifyError('There was nobody to email.');
}

const words = {
  subject: rules.text(150).required('Give it a subject.'),
  message: rules.text(10_000).required('Write the message.'),
  personal: y.boolean().required(),
};
export const writeSchema = y.object(words);
export const mailSchema = y.object({ employees: y.array().of(y.string().required()).required().min(1, 'Choose at least one person.').max(200, 'Choose at most 200 people.'), ...words });

const EMPTY = { subject: '', message: '', personal: false };

const Words = () => (
  <>
    <FormText name="subject" label="Subject" required />
    <FormText name="message" label="Message" required multiline minRows={6} hint="It starts with a greeting and ends with your organization’s name." />
    <FormSwitch name="personal" label="To their personal address" hint="For people who cannot open their work email. Off: the work email." />
  </>
);

/** One email to one employee, from their page. */
export function WriteDialog({ org, employee, onClose, onDone }: Readonly<{ org: string; employee: Rec; onClose: () => void; onDone: () => void }>) {
  const form = useSchemaForm(writeSchema, {
    defaultValues: EMPTY,
    onSubmit: async (values) => {
      tellSent(await hrPost<Sent>(org, 'mails', { employees: [employee.id], ...values }));
      onDone();
    },
  });
  return <FormDialog title={`Email to ${text(employee, 'name')}`} submitLabel="Send" busyLabel="Sending…" maxWidth="md" form={form} onClose={onClose}><Words /></FormDialog>;
}

function WriteForm({ org, staff, onSent }: Readonly<{ org: string; staff: Rec[]; onSent: () => void }>) {
  const confirm = useConfirm();
  const defaults = { employees: [] as string[], ...EMPTY };
  const form = useSchemaForm(mailSchema, {
    defaultValues: defaults,
    onSubmit: async (values: InferType<typeof mailSchema>) => {
      const n = values.employees.length;
      if (!(await confirm({ title: `Email ${n} ${n === 1 ? 'person' : 'people'}?`, message: 'An email cannot be taken back.', confirmLabel: 'Send' }))) return;
      tellSent(await hrPost<Sent>(org, 'mails', values));
      form.reset(defaults);
      onSent();
    },
  });
  return (
    <Card title="New email">
      <Form form={form}>
        <FormAutocomplete name="employees" label="To" required multiple options={peopleOptions(staff)} hint="Everyone gets an email of their own." />
        <Words />
        <FormSubmit busyLabel="Sending…">Send the email</FormSubmit>
      </Form>
    </Card>
  );
}

const COLUMNS: DataColumn<Mail>[] = [
  { field: 'name', header: 'Employee', hideable: false },
  { field: 'subject', header: 'Subject' },
  { field: 'kind', header: 'About', type: 'enum', options: picks(KIND) },
  { field: 'status', header: 'Status', type: 'enum', options: picks(MAIL_STATUS), render: (m) => <StatusChip label={label(MAIL_STATUS, m.status)} tone={MAIL_TONE[m.status]} /> },
  { field: 'at', header: 'When', type: 'datetime', render: (m) => formatDateTime(m.at) },
  { field: 'by', header: 'By' },
  { field: 'error', header: 'What went wrong' },
  { field: 'to', header: 'Address', hidden: true },
  { field: 'text', header: 'Message', hidden: true },
];

export function Emails({ title }: Readonly<{ title: string }>) {
  const { org, canAct } = useHr();
  const staff = useEmployees(org, canAct);
  const sent = useApi<{ items: Mail[] }>(canAct ? hrApi(org, 'mails') : null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={canAct ? 'Write to employees by email, and see what became of payslips, letters and messages.' : undefined} />
      {canAct ? (
        <>
          <WriteForm org={org} staff={staff} onSent={sent.reload} />
          <Loaded state={sent}>
            {({ items }) => <DataTable tableId="hr-mails" ariaLabel="Sent emails" columns={COLUMNS} rows={items} getRowId={(m) => m.id} savedViews={false} emptyText="Nothing was sent yet." />}
          </Loaded>
        </>
      ) : <NoAccess />}
    </Stack>
  );
}
