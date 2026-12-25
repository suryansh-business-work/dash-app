/** The profile's dialogs: personal details, job change, pay revision, bank details, exit, cancel exit and rehire. */
import { dates, FormCheckbox, FormDate, FormDialog, FormSelect, FormText, orgCurrency, useChoices, useSchemaForm, t } from '@dashapp/platform-ui';
import { hrPost, num, parseJson, text, type CompLine, type Rec } from '../api.ts';
import { tellAccess, type AccessAnswer } from './access.ts';
import { More, Row } from '../common.tsx';
import { JOB_REASON, picks } from '../labels.ts';
import { NoteDialog } from '../NoteDialog.tsx';
import { contactParts } from './contact.ts';
import { BankFields, JobFields, PersonalFields, useFollowing, type JobLists } from './fields.tsx';
import { PayFields } from './PayLines.tsx';
import { PersonPicker } from './PersonPicker.tsx';
import { typed } from '../payrules/rules.ts';
import { bankChangeSchema, byRate, EMPTY_BANK, emptyPay, exitSchema, jobChangeSchema, MSG, payBody, paySchema, personalBody, personalSchema, rehireSchema, type JobValues } from './schemas.ts';
import { fromTemplate, type TemplateLine } from './template.ts';

type Base = Readonly<{ org: string; employee: Rec; onClose: () => void; onDone: () => void }>;

/** The texts of a record a form opens with. */
const texts = <K extends string>(rec: Rec, ...keys: K[]) => Object.fromEntries(keys.map((key) => [key, text(rec, key)])) as Record<K, string>;

/** The job on record. */
const jobOf = (employee: Rec, employmentType: string): JobValues => ({
  ...texts(employee, 'jobTitle', 'department', 'location', 'probationEndDate'), managerId: text(employee, 'manager'),
  employmentType: text(employee, 'employmentType') || employmentType, noticePeriodDays: String(num(employee, 'noticePeriodDays') ?? 30),
});

/** Sends a change of the employee, and closes. */
const sender = ({ org, employee, onDone }: Base, action: string) => async (body: unknown) => {
  tellAccess(await hrPost<AccessAnswer>(org, `employees/${employee.id}/${action}`, body));
  onDone();
};

export function PersonalDialog(props: Base) {
  const send = sender(props, 'personal');
  const form = useSchemaForm(personalSchema(), {
    defaultValues: {
      ...texts(props.employee, 'name', 'phone', 'personalEmail', 'dateOfBirth', 'gender', 'address', 'permanentAddress'), ...contactParts(text(props.employee, 'emergencyContact')),
    },
    onSubmit: (values) => send(personalBody(values)),
  });
  return <FormDialog title="Edit personal details" form={form} onClose={props.onClose}><PersonalFields /></FormDialog>;
}

export function JobDialog({ managers, departments, locations, ...props }: Base & JobLists) {
  const employment = useChoices('employees', 'employmentType');
  const form = useSchemaForm(jobChangeSchema(text(props.employee, 'joinDate')), {
    defaultValues: { ...jobOf(props.employee, employment.initial('full-time')), reason: 'promotion', effectiveDate: dates.todayKey(), note: '' },
    onSubmit: sender(props, 'job'),
  });
  return (
    <FormDialog title="Change job" form={form} onClose={props.onClose}>
      <JobFields managers={managers} departments={departments} locations={locations}>
        <Row>
          <FormSelect name="reason" label="Reason for the change" options={picks(JOB_REASON)} />
          <FormDate name="effectiveDate" label="Effective date" hint="Today or earlier." />
        </Row>
      </JobFields>
      <More title={t('Note')}>
        <FormText name="note" label="Note (optional)" hint="Kept in the employee’s history." multiline minRows={2} />
      </More>
    </FormDialog>
  );
}

/** What a revision starts from: the pay in force, or the salary template when there is none. */
function payToRevise(revisions: Rec[], template: TemplateLine[]) {
  const today = dates.todayKey();
  const empty = emptyPay(today, 'revision');
  const current = revisions.find((r) => text(r, 'effectiveFrom') <= today);
  const lines = parseJson<CompLine[]>(current?.values.lines, []);
  const now = { ...empty, currency: text(current, 'currency') || orgCurrency(), payType: text(current, 'payTypeId'), basis: text(current, 'basis') };
  if (current && byRate(now.basis)) return { ...now, rate: typed(num(current, 'rate')) };
  if (lines.length) return { ...now, lines: fromTemplate(lines) };
  return template.length ? { ...empty, lines: fromTemplate(template) } : empty;
}

export function PayDialog({ template, revisions, ...props }: Base & Readonly<{ template: TemplateLine[]; revisions: Rec[] }>) {
  const send = sender(props, 'compensation');
  const form = useSchemaForm(paySchema(), { defaultValues: payToRevise(revisions, template), onSubmit: (values) => send(payBody(values)) });
  return <FormDialog title="Revise pay" maxWidth="md" form={form} onClose={props.onClose}><PayFields template={template} /></FormDialog>;
}

export function BankDialog(props: Base) {
  const form = useSchemaForm(bankChangeSchema(), {
    defaultValues: { ...EMPTY_BANK, ...texts(props.employee, 'ifsc', 'bankName', 'pan', 'uan'), accountName: text(props.employee, 'bankAccountName'), reason: '' },
    onSubmit: sender(props, 'bank'),
  });
  return (
    <FormDialog title="Edit bank details" form={form} onClose={props.onClose}>
      <BankFields>
        <FormText name="reason" label="Reason" multiline minRows={2} />
      </BankFields>
    </FormDialog>
  );
}

export function ExitDialog({ managers, reports, ...props }: Base & Readonly<{ managers: Rec[]; reports: number }>) {
  const { employee } = props;
  const kinds = useChoices('employees', 'exitType');
  const notice = num(employee, 'noticePeriodDays');
  const form = useSchemaForm(exitSchema(text(employee, 'joinDate'), reports > 0), {
    defaultValues: { exitType: kinds.initial('resignation'), resignationDate: '', exitDate: '', reason: '', eligibleForRehire: true, handOverTo: '', removeAccess: true },
    onSubmit: sender(props, 'exit'),
  });
  // The last day follows from the resignation and the notice period until someone chooses another one.
  const resigned = useFollowing(form, 'exitDate', (day) => (notice !== null && dates.isDay(day) ? dates.addDays(day, notice) : ''));
  return (
    <FormDialog title="Record exit" danger submitLabel="Record exit" form={form} onClose={props.onClose}>
      <FormSelect name="exitType" label="Exit type" options={kinds.offered(form.watch('exitType'))} />
      <Row>
        <FormDate name="resignationDate" label="Resignation date" onChange={resigned} />
        <FormDate name="exitDate" label="Last working day" required hint="A date before today ends the employment now; otherwise notice is served until then." />
      </Row>
      {reports > 0 && (
        <PersonPicker name="handOverTo" label="Their reports go to" people={managers}
          hint={`${reports} ${reports === 1 ? 'person reports' : 'people report'} to ${text(employee, 'name')} and ${reports === 1 ? 'moves' : 'move'} to this person now.`} />
      )}
      <More title={t('Reason and follow-up')}>
        <FormText name="reason" label="Reason" multiline minRows={2} />
        <FormCheckbox name="eligibleForRehire" label="Eligible for rehire" />
        <FormCheckbox name="removeAccess" label="Ask Admin to remove their account" hint="On the last working day. Admin decides." />
      </More>
    </FormDialog>
  );
}

export function CancelExitDialog({ org, employee, ...dialog }: Base) {
  return (
    <NoteDialog
      {...dialog} title="Cancel exit" submitLabel="Cancel exit" label="Reason" why={MSG.reasonRequired}
      description={`Keep ${text(employee, 'name')}? Their exit on ${text(employee, 'exitDate')} is cancelled.`}
      send={(reason) => hrPost(org, `employees/${employee.id}/exit/cancel`, { reason })}
    />
  );
}

export function RehireDialog({ managers, departments, locations, ...props }: Base & JobLists) {
  const employment = useChoices('employees', 'employmentType');
  const send = sender(props, 'rehire');
  const form = useSchemaForm(rehireSchema(text(props.employee, 'exitDate')), {
    defaultValues: { ...jobOf(props.employee, employment.initial('full-time')), joinDate: '', probationEndDate: '', reason: '', restoreAccess: true },
    onSubmit: (values) => {
      // Their old manager may have left meanwhile; then they report to nobody until someone is chosen.
      const gone = managers.length > 0 && !managers.some((m) => m.id === values.managerId);
      // What is left empty is cleared on the record.
      return send({ department: '', location: '', managerId: '', ...values, ...(gone && { managerId: '' }) });
    },
  });
  return (
    <FormDialog title="Rehire" submitLabel="Rehire" form={form} onClose={props.onClose}
      description={`${text(props.employee, 'name')} keeps their record and code, and can use the Employee portal again.`}>
      <JobFields managers={managers} departments={departments} locations={locations} withJoinDate>
        <FormText name="reason" label="Reason" multiline minRows={2} />
      </JobFields>
      <More title={t('Account')}>
        <FormCheckbox name="restoreAccess" label="Ask Admin to give their account back" hint="With the portals it opened before. Admin decides." />
      </More>
    </FormDialog>
  );
}
