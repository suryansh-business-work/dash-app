/** The employee forms' field groups (personal, job, bank), shared by the hire wizard and the profile dialogs. */
import { FormDate, FormNumber, FormSelect, FormText, listQuery, moduleApi, useApi, useChoices, useFormScope, withQuery, type AnyForm, t } from '@dashapp/platform-ui';
import { useRef, type ReactNode } from 'react';
import { hrApi, parseJson, useEvery, type Rec, type SettingsAnswer } from '../api.ts';
import { asChoices, More, Row } from '../common.tsx';
import { PersonPicker } from './PersonPicker.tsx';
import type { TemplateLine } from './template.ts';

const BY_NAME = { sort: { field: 'name', dir: 'asc' } } as const;

const NOBODY: Rec[] = [];

/** Everyone on record, by name (the person pickers and the org chart). */
export const useEmployees = (org: string, enabled = true): Rec[] => useEvery(org, 'employees', BY_NAME, enabled).data ?? NOBODY;

/** The employees that match a search, by name. */
export const employeesPath = (org: string, q: string) => withQuery(moduleApi(org, 'employees'), listQuery({ q, ...BY_NAME, pageSize: 100 }));

/** HR settings, for the defaults the forms start from. */
export function useSettings(org: string, enabled = true) {
  const state = useApi<SettingsAnswer>(enabled ? hrApi(org, 'settings') : null);
  const s = state.data?.settings ?? null;
  const tags = (key: string) => (Array.isArray(s?.values[key]) ? (s?.values[key] as string[]) : []);
  return {
    ...state,
    noticeDays: typeof s?.values.defaultNoticeDays === 'number' ? s.values.defaultNoticeDays : 30,
    departments: tags('departments'),
    locations: tags('locations'),
    template: parseJson<TemplateLine[]>(s?.values.salaryTemplate, []),
    /** The next free code, as the server would give it. */
    nextCode: state.data?.nextCode ?? null,
  };
}

/** A day of a form that follows from another one until someone chooses it: give the answer the other day's new values. */
export function useFollowing(form: AnyForm, name: string, from: (day: string) => string) {
  const followed = useRef('');
  return (day: string) => {
    const next = from(day);
    if (form.getValues(name) === followed.current) form.setValue(name, next, { shouldValidate: name in form.errors });
    followed.current = next;
  };
}

export function PersonalFields() {
  const genders = useChoices('employees', 'gender');
  const gender = useFormScope().watch('gender');
  return (
    <>
      <FormText name="name" label="Name" required />
      <More title={t('Contact and address')}>
        <Row>
          <FormText name="phone" label="Phone" type="tel" />
          <FormText name="personalEmail" label="Personal email" type="email" />
        </Row>
        <FormText name="address" label="Address" multiline minRows={2} />
        <FormText name="permanentAddress" label="Permanent address" hint="When it is another one." multiline minRows={2} />
      </More>
      <More title={t('About them')}>
        <Row>
          <FormDate name="dateOfBirth" label="Date of birth" />
          <FormSelect name="gender" label="Gender" options={genders.offered(gender)} none="Not given" />
        </Row>
      </More>
      <More title={t('Emergency contact')}>
        <Row>
          <FormText name="contactName" label="Emergency contact" hint="Who to call, by name." />
          <FormText name="contactRelation" label="Relation" hint="Such as brother or friend." />
        </Row>
        <FormText name="contactPhone" label="Emergency phone" type="tel" />
      </More>
    </>
  );
}

/** A name of the organization's list; typed while there is no list. */
const Listed = ({ names, ...props }: Readonly<{ name: string; label: string; names: string[] }>) => (
  names.length ? <FormSelect {...props} options={asChoices(names)} none="None" /> : <FormText {...props} />
);

export type JobLists = Readonly<{ managers: Rec[]; departments: string[]; locations: string[] }>;
type JobProps = JobLists & Readonly<{
  withEmail?: boolean; withJoinDate?: boolean; onJoined?: (day: string) => void;
  /** More of the form's fields that are shown at once. */
  children?: ReactNode;
}>;

export function JobFields({ managers, departments, locations, withEmail, withJoinDate, onJoined, children }: JobProps) {
  const employment = useChoices('employees', 'employmentType');
  const employmentType = useFormScope().watch('employmentType');
  return (
    <>
      {withEmail && <FormText name="email" label="Work email" type="email" required hint="They open the Employee portal with this email." />}
      <FormText name="jobTitle" label="Job title" required />
      <Row>
        <FormSelect name="employmentType" label="Employment type" options={employment.offered(employmentType)} />
        {withJoinDate && <FormDate name="joinDate" label="Date of joining" required onChange={onJoined} />}
      </Row>
      {children}
      <More title={t('Team and place')}>
        <Row>
          <Listed name="department" label="Department" names={departments} />
          <Listed name="location" label="Work location" names={locations} />
        </Row>
        <PersonPicker name="managerId" label="Reports to" people={managers} empty="Nobody" />
      </More>
      <More title={t('Probation and notice')}>
        <FormDate name="probationEndDate" label="Probation ends" />
        <FormNumber name="noticePeriodDays" label="Notice period (days)" hint="Defaults from HR settings." />
      </More>
    </>
  );
}

/** `at` is where the form keeps them ("bank." in the hire). */
export const BankFields = ({ at = '', children }: Readonly<{ at?: string; children?: ReactNode }>) => (
  <>
    <FormText name={`${at}accountName`} label="Account holder name" />
    <Row>
      <FormText name={`${at}accountNumber`} label="Account number" />
      <FormText name={`${at}ifsc`} label="Bank code" hint="IFSC, sort code, routing number, SWIFT or IBAN." />
    </Row>
    {children}
    <More title={t('Bank name and tax IDs')}>
      <FormText name={`${at}bankName`} label="Bank name" />
      <Row>
        <FormText name={`${at}pan`} label="Tax ID" hint="PAN, SSN, TIN or VAT number." />
        <FormText name={`${at}uan`} label="Social security number" hint="UAN, National Insurance or pension number." />
      </Row>
    </More>
  </>
);
