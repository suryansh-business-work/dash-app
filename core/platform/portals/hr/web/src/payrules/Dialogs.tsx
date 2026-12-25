/** The forms of the payroll rules: a pay type, a deduction, a tax table. */
import { FormAutocomplete, FormDialog, FormMoney, FormNumber, FormRows, FormSelect, FormSwitch, FormTags, FormText, useFormScope, useSchemaForm, t } from '@dashapp/platform-ui';
import { More, Row } from '../common.tsx';
import { picks } from '../labels.ts';
import { BASE, BASIS, BASIS_HINT, HOW, payTypeSchema, ROUNDING, saveRule, schemeSchema, tableSchema, typed, type PayRules, type PayType, type Scheme, type TaxTable } from './rules.ts';

type Base<T> = Readonly<{ org: string; rules: PayRules; entry: T | null; onClose: () => void; onDone: () => void }>;

const ANY_STEP = { htmlInput: { step: 'any', min: 0 } };

export function PayTypeDialog({ org, rules, entry, onClose, onDone }: Base<PayType>) {
  const form = useSchemaForm(payTypeSchema, {
    defaultValues: { name: entry?.name ?? '', basis: entry?.basis ?? 'month', active: entry?.active ?? true },
    onSubmit: async (values) => { await saveRule(org, 'pay-types', entry?.id ?? null, rules.version, values); onDone(); },
  });
  return (
    <FormDialog title={entry ? `Edit ${entry.name}` : 'New pay type'} form={form} onClose={onClose}>
      <FormText name="name" label="Name" required />
      <FormSelect name="basis" label="How it is paid" options={picks(BASIS)} disabled={!!entry} hint={entry ? 'This stays as it is: pay that was set uses it.' : BASIS_HINT} />
      <FormSwitch name="active" label="In use" hint="Off: it stays where it is set and is not offered for anything new." />
    </FormDialog>
  );
}

/** One row of wages up to an amount. */
const upTo = (name: string, label: string) => <FormMoney name={name} label={label} hint="Empty: without an end. Only for the last one." />;

function Shares() {
  const how = String(useFormScope().watch('how'));
  if (how === 'bands') {
    return (
      <FormRows name="bands" label="Wage bands" rowTitle={(_, i) => `Band ${i + 1}`} addLabel="Add band" newRow={() => ({ upTo: '', employee: '', employer: '' })} max={20}>
        {(nameOf) => (
          <>
            {upTo(nameOf('upTo'), 'Monthly wage up to')}
            <Row><FormMoney name={nameOf('employee')} label="Employee pays" /><FormMoney name={nameOf('employer')} label="Employer pays" /></Row>
          </>
        )}
      </FormRows>
    );
  }
  const Share = how === 'percent' ? FormNumber : FormMoney;
  const unit = how === 'percent' ? ' (%)' : '';
  return <Row><Share name="employee" label={`Employee pays${unit}`} slotProps={ANY_STEP} /><Share name="employer" label={`Employer pays${unit}`} slotProps={ANY_STEP} /></Row>;
}

export function SchemeDialog({ org, rules, entry: e, onClose, onDone }: Base<Scheme>) {
  const form = useSchemaForm(schemeSchema, {
    defaultValues: {
      name: e?.name ?? '', how: e?.how ?? 'percent', base: e?.base ?? 'gross', lines: e?.lines ?? [], employee: typed(e?.employee), employer: typed(e?.employer),
      bands: (e?.bands ?? []).map((b) => ({ upTo: typed(b.upTo), employee: typed(b.employee), employer: typed(b.employer) })),
      ceiling: typed(e?.ceiling), limit: typed(e?.limit), countries: e?.countries ?? [], employmentTypes: e?.employmentTypes ?? [], from: e?.from ?? '', until: e?.until ?? '',
      beforeTax: e?.beforeTax ?? false, rounding: e?.rounding ?? 'cent', active: e?.active ?? true,
    },
    onSubmit: async (values) => { await saveRule(org, 'deductions', e?.id ?? null, rules.version, values); onDone(); },
  });
  const base = form.watch('base');
  return (
    <FormDialog title={e ? `Edit ${e.name}` : 'New deduction'} maxWidth="md" form={form} onClose={onClose}
      description="It is worked out on every salary of every run. The rates are yours to set and to keep up to date.">
      <FormText name="name" label="Name" required hint="Payslips show it." />
      <Row>
        <FormSelect name="how" label="Worked out as" options={picks(HOW)} />
        <FormSelect name="base" label="On" options={picks(BASE)} />
      </Row>
      {base === 'lines' && <FormTags name="lines" label="Earnings that count" required hint="The names of the pay lines. Press Enter after each." />}
      <Shares />
      <More title={t('Wage limits')}>
        <Row>
          <FormMoney name="ceiling" label="Count wages up to" hint="What is above it is left out. Empty: all of it." />
          <FormMoney name="limit" label="Only for wages up to" hint="Who earns more pays nothing. Empty: everyone." />
        </Row>
      </More>
      <More title={t('Who and when it applies to')}>
        <Row>
          <FormAutocomplete name="countries" label="Countries" multiple options={rules.countries} hint="Empty: everywhere." />
          <FormAutocomplete name="employmentTypes" label="Employment types" multiple options={rules.employmentTypes} hint="Empty: all of them." />
        </Row>
        <Row>
          <FormText name="from" label="First month" placeholder="YYYY-MM" hint="Empty: always." />
          <FormText name="until" label="Last month" placeholder="YYYY-MM" hint="Empty: without an end." />
        </Row>
      </More>
      <More title={t('More options')}>
        <FormSelect name="rounding" label="Rounded" options={picks(ROUNDING)} />
        <FormSwitch name="beforeTax" label="The employee’s share comes off before income tax" />
        <FormSwitch name="active" label="In use" />
      </More>
    </FormDialog>
  );
}

export function TableDialog({ org, rules, entry: e, onClose, onDone }: Base<TaxTable>) {
  const form = useSchemaForm(tableSchema, {
    defaultValues: {
      name: e?.name ?? '', year: typed(e?.year ?? rules.taxYear), slabs: (e?.slabs ?? [{ upTo: null, percent: 0 }]).map((s) => ({ upTo: typed(s.upTo), percent: typed(s.percent) })),
      standardDeduction: typed(e?.standardDeduction), rebateLimit: typed(e?.rebateLimit), rebateMax: typed(e?.rebateMax), cess: typed(e?.cess), active: e?.active ?? true,
    },
    onSubmit: async (values) => { await saveRule(org, 'tax-tables', e?.id || null, rules.version, values); onDone(); },
  });
  return (
    <FormDialog title={e?.id ? `Edit ${e.name} ${e.year}` : 'New tax table'} maxWidth="md" form={form} onClose={onClose} description="All amounts are for a whole tax year.">
      <Row>
        <FormText name="name" label="Name" required hint="Keep the same name every year, so that people’s choice of it stays." />
        <FormNumber name="year" label="The tax year starts in" required />
      </Row>
      <FormRows name="slabs" label="Slabs" rowTitle={(_, i) => `Slab ${i + 1}`} addLabel="Add slab" newRow={() => ({ upTo: '', percent: '' })} min={1} max={20}>
        {(nameOf) => <Row>{upTo(nameOf('upTo'), 'Income up to')}<FormNumber name={nameOf('percent')} label="Tax (%)" slotProps={ANY_STEP} /></Row>}
      </FormRows>
      <More title={t('Relief, surcharge and use')}>
        <FormMoney name="standardDeduction" label="Taken off the income first" hint="An amount everybody may earn without tax." />
        <Row>
          <FormMoney name="rebateLimit" label="Rebate up to an income of" hint="Empty: no rebate." />
          <FormMoney name="rebateMax" label="Most tax that is waived" />
        </Row>
        <FormNumber name="cess" label="Surcharge on the tax (%)" slotProps={ANY_STEP} />
        <FormSwitch name="active" label="In use" />
      </More>
    </FormDialog>
  );
}
