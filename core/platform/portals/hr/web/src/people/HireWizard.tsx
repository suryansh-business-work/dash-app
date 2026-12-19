/** Hire someone in steps: personal details, job, pay, bank and IDs, then a review. */
import { FormCheckbox, formatMoney, FormSelect, FormText, KeyValues, SectionHeader, useApi, useChoices, useSchemaForm, Wizard, type WizardStep } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect } from 'react';
import { hrApi, hrPost, text, useEvery, type Rec } from '../api.ts';
import { ACCOUNT_ROLE, tellAccess, type AccessAnswer, type AccessChoices } from './access.ts';
import { AccountFields } from './AccountPanel.tsx';
import { contactLine } from './contact.ts';
import { BankFields, JobFields, PersonalFields, useEmployees, useFollowing, useSettings } from './fields.tsx';
import { PayFields } from './PayLines.tsx';
import { byRate, EMPTY_BANK, EMPTY_PERSONAL, emptyPay, hireBody, hireSchema, payTotals, type HireValues, type PayValues } from './schemas.ts';

const BY_NAME = { sort: { field: 'name', dir: 'asc' } } as const;

/** Candidates nobody has hired or turned down. */
const isOpen = (c: Rec) => !text(c, 'employeeRecord') && !['hired', 'rejected'].includes(text(c, 'stage'));

type Props = Readonly<{ org: string; email: string; onDone: (employee: Rec) => void; onCancel: () => void }>;

export function HireWizard({ org, email, onDone, onCancel }: Props) {
  const employment = useChoices('employees', 'employmentType');
  const settings = useSettings(org);
  const managers = useEmployees(org).filter((e) => e.values.status !== 'exited');
  const candidates = (useEvery(org, 'candidates', BY_NAME).data ?? []).filter(isOpen);
  const form = useSchemaForm(hireSchema(), {
    defaultValues: {
      ...EMPTY_PERSONAL, candidateId: '', member: '', employeeCode: '', email, jobTitle: '', department: '', location: '', managerId: '', employmentType: employment.initial('full-time'),
      joinDate: '', probationEndDate: '', noticePeriodDays: '30', includePay: true, compensation: emptyPay('', 'hire'), bank: EMPTY_BANK,
      askAccount: true as boolean, account: { role: 'member', portals: ['employee'] },
    } satisfies HireValues,
    onSubmit: async (values) => {
      const made = await hrPost<AccessAnswer & { employee: Rec }>(org, 'hire', hireBody(values));
      tellAccess(made);
      onDone(made.employee);
    },
  });
  const { setValue } = form;
  useEffect(() => setValue('noticePeriodDays', String(settings.noticeDays)), [setValue, settings.noticeDays]);
  // Pay starts on the joining date until someone chooses another day.
  const joined = useFollowing(form, 'compensation.effectiveFrom', (day) => day);
  const values = form.watch();
  const access = useApi<AccessChoices>(hrApi(org, `access?department=${encodeURIComponent(values.department)}`)).data;
  const free = access?.members ?? [];
  const account = free.find((m) => m.email === values.email.trim().toLowerCase());
  const known = Boolean(account);
  useEffect(() => setValue('askAccount', !known), [setValue, known]);

  /** Takes over what the candidate told us; what they left out stays as typed. */
  const takeOver = (id: string) => {
    const told = candidates.find((c) => c.id === id);
    for (const [name, key] of [['name', 'name'], ['phone', 'phone'], ['personalEmail', 'email'], ['jobTitle', 'role']] as const) {
      if (told && text(told, key)) setValue(name, text(told, key), { shouldValidate: name in form.errors });
    }
  };

  const steps: WizardStep[] = [
    {
      label: 'Personal',
      fields: ['candidateId', 'employeeCode', ...Object.keys(EMPTY_PERSONAL)],
      content: (
        <Stack spacing={2}>
          {candidates.length > 0 && (
            <FormSelect name="candidateId" label="From a candidate" none="No candidate" hint="Fills in what they told us, and marks them as hired." onChange={takeOver}
              options={candidates.map((c) => ({ value: c.id, label: [text(c, 'name'), text(c, 'role')].filter(Boolean).join(', ') }))} />
          )}
          <FormText name="employeeCode" label="Employee code" hint={settings.nextCode ? `Leave empty to use the next code, ${settings.nextCode}.` : 'Leave empty to use the next code.'} />
          <PersonalFields />
        </Stack>
      ),
    },
    {
      label: 'Job',
      fields: ['email', 'jobTitle', 'department', 'location', 'managerId', 'employmentType', 'joinDate', 'probationEndDate', 'noticePeriodDays'],
      content: <Stack spacing={2}>
        {free.length > 0 && (
          <FormSelect name="member" label="Someone with an account" none="No, or not known" hint="People of your organization without an employee record. Fills in their work email."
            options={free.map((m) => ({ value: m.email, label: m.email }))} onChange={(chosen) => chosen && setValue('email', chosen, { shouldValidate: true })} />
        )}
        <JobFields managers={managers} departments={settings.departments} locations={settings.locations} withEmail withJoinDate onJoined={joined} /></Stack>,
    },
    {
      label: 'Account',
      optional: true,
      fields: ['askAccount', 'account'],
      content: (
        <Stack spacing={2}>
          {account ? <Alert severity="info">They have an account already. You can ask for other portals later, on their page.</Alert> : (
            <>
              <Typography variant="body2" color="text.secondary">With an account they sign in with their work email. Admin gets your request and sends the invitation.</Typography>
              <FormCheckbox name="askAccount" label="Ask Admin for an account" />
              {values.askAccount && <AccountFields at="account." portals={access?.portals ?? []} usual={access?.usual ?? []} />}
            </>
          )}
        </Stack>
      ),
    },
    {
      label: 'Pay',
      optional: true,
      fields: ['includePay', 'compensation'],
      content: (
        <Stack spacing={2}>
          <Typography variant="body2" color="text.secondary">Add pay now or later from their profile.</Typography>
          <FormCheckbox name="includePay" label="Add pay now" />
          {values.includePay && <PayFields at="compensation." template={settings.template} />}
        </Stack>
      ),
    },
    {
      label: 'Bank & IDs',
      optional: true,
      fields: ['bank'],
      content: (
        <Stack spacing={2}>
          <Typography variant="body2" color="text.secondary">Optional — HR can add these later.</Typography>
          <BankFields at="bank." />
        </Stack>
      ),
    },
    { label: 'Review', content: <Review values={values} managerName={text(managers.find((m) => m.id === values.managerId), 'name')} /> },
  ];

  return (
    <Stack spacing={2}>
      <SectionHeader title="Add employee" description="Hire someone: their details, job, account and pay." />
      <Wizard steps={steps} submitLabel="Hire employee" form={form} onCancel={onCancel} />
    </Stack>
  );
}

const paid = (pay: PayValues) => (byRate(pay.basis) ? `${formatMoney(Number(pay.rate))} ${pay.basis === 'day' ? 'a day' : 'an hour'}` : `${formatMoney(payTotals(pay.lines).gross)} gross a month`);

function Review({ values, managerName }: Readonly<{ values: HireValues; managerName: string }>) {
  const employment = useChoices('employees', 'employmentType');
  return (
    <Stack spacing={2}>
      <Typography variant="body2" color="text.secondary">Check the details, then hire.</Typography>
      <KeyValues items={[
        ['Name', values.name],
        ['Work email', values.email],
        ['Employee code', values.employeeCode.toUpperCase() || 'Next in sequence'],
        ['Job title', values.jobTitle],
        ['Department', values.department],
        ['Emergency contact', contactLine(values)],
        ['Reports to', managerName],
        ['Employment type', employment.label(values.employmentType)],
        ['Date of joining', values.joinDate],
        ['Account', values.askAccount ? `Ask Admin: ${ACCOUNT_ROLE[values.account.role]}, ${values.account.portals.length} ${values.account.portals.length === 1 ? 'portal' : 'portals'}` : 'Not asked for'],
        ['Pay', values.includePay ? `${paid(values.compensation)}, from ${values.compensation.effectiveFrom}` : 'No pay yet'],
        ['Bank account', values.bank.accountNumber ? `${values.bank.accountName} · ${values.bank.ifsc.toUpperCase()}` : 'No bank details yet'],
      ]} />
    </Stack>
  );
}
