/** Payroll rules: how people are paid, what is taken from pay and how income tax is withheld. All of it is the organization's own. */
import {
  Card, DataTable, errorMessage, Form, formatDateTime, formatMoney, FormMoney, FormNumber, FormRows, FormSelect, FormSubmit, FormSwitch, FormText, KeyValues, notifyError, notifySuccess, SectionHeader,
  StatusChip, UrlTabs, useApi, useConfirm, useSchemaForm, type DataColumn,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ComponentType } from 'react';
import { hrApi, hrPost } from '../api.ts';
import { asChoices, Loaded, NoAccess, Row, useHr } from '../common.tsx';
import { MONTHS, picks } from '../labels.ts';
import { Amounts } from '../payroll/parts.tsx';
import { PayTypeDialog, SchemeDialog, TableDialog } from './Dialogs.tsx';
import { BASE, BASIS, marksSchema, MODE, removeRule, ROUNDING, saveRule, shareText, startRules, taxSchema, trySchema, typed, type Part, type PayRules as Rules, type PayType, type Scheme, type TaxTable, type Tried } from './rules.ts';

type TabProps = Readonly<{ org: string; rules: Rules; reload: () => void }>;
type Entry = { id: string; name: string; active: boolean };

type ListProps<T extends Entry> = TabProps & Readonly<{
  part: Part; title: string; one: string; about: string; rows: T[]; columns: DataColumn<T>[];
  dialog: ComponentType<{ org: string; rules: Rules; entry: T | null; onClose: () => void; onDone: () => void }>;
  nameOf?: (entry: T) => string;
  /** Opens the form filled in from an entry, as a new one. */
  copy?: (entry: T) => T;
}>;

/** One list of the rules: open an entry to change it, add one, or remove one. */
function RuleList<T extends Entry>({ org, rules, reload, part, title, one, about, rows, columns, dialog: Dialog, nameOf = (e) => e.name, copy }: ListProps<T>) {
  const confirm = useConfirm();
  const [open, setOpen] = useState<T | 'new' | null>(null);
  const remove = async (entry: T) => {
    if (!(await confirm({ title: `Remove “${nameOf(entry)}”?`, message: 'Salaries that were released stay as they were. Work drafts out again afterwards.', confirmLabel: 'Remove', destructive: true }))) return;
    try {
      await removeRule(org, part, entry.id);
      notifySuccess(`“${nameOf(entry)}” is removed.`);
      reload();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  const all: DataColumn<T>[] = [
    { field: 'name', header: 'Name', hideable: false },
    ...columns,
    { field: 'active', header: 'In use', type: 'boolean', render: (e) => <StatusChip label={e.active ? 'In use' : 'Off'} tone={e.active ? 'good' : 'neutral'} /> },
    {
      field: 'actions', header: 'Actions', type: 'actions', render: (e) => (
        <Stack direction="row" spacing={1}>
          <Button size="small" color="inherit" variant="outlined" aria-label={`Edit ${nameOf(e)}`} onClick={() => setOpen(e)}>Edit</Button>
          {copy && <Button size="small" color="inherit" aria-label={`Copy ${nameOf(e)}`} onClick={() => setOpen(copy(e))}>Copy</Button>}
          <Button size="small" color="error" aria-label={`Remove ${nameOf(e)}`} onClick={() => void remove(e)}>Remove</Button>
        </Stack>
      ),
    },
  ];
  return (
    <Stack spacing={1.5}>
      <Typography color="text.secondary">{about}</Typography>
      <DataTable tableId={`hr-rules-${part}`} ariaLabel={title} columns={all} rows={rows} getRowId={(e) => e.id} rowLabel={nameOf} savedViews={false} emptyText={`No ${one} yet.`}
        toolbarActions={<Button variant="contained" color="inherit" onClick={() => setOpen('new')}>{`New ${one}`}</Button>} />
      {open && <Dialog org={org} rules={rules} entry={open === 'new' ? null : open} onClose={() => setOpen(null)} onDone={() => { setOpen(null); notifySuccess('Saved.'); reload(); }} />}
    </Stack>
  );
}

/** Which marks of the attendance sheet count as a day worked, for people with a daily or hourly rate. */
function Marks({ org, rules, reload }: TabProps) {
  const form = useSchemaForm(marksSchema, {
    defaultValues: { marks: rules.marks.map((m) => ({ mark: m.mark, part: typed(m.part) })) },
    onSubmit: async ({ marks }) => {
      await saveRule(org, 'marks', 'rule', rules.version, marks);
      notifySuccess('Saved.');
      reload();
    },
  });
  return (
    <Card title="Time worked">
      <Form form={form}>
        <Typography variant="body2" color="text.secondary">
          People with a daily rate are paid for the days of their attendance marks, and with an hourly rate for the hours on them. HR can enter the time on a salary instead.
        </Typography>
        {rules.marks.map((m, i) => (
          <FormNumber key={m.mark} name={`marks.${i}.part`} label={`${m.label} counts as`} hint="Part of a day, from 0 to 1." slotProps={{ htmlInput: { step: 0.25, min: 0, max: 1 } }} />
        ))}
        <FormSubmit>Save what counts</FormSubmit>
      </Form>
    </Card>
  );
}

const typeColumns: DataColumn<PayType>[] = [
  { field: 'basis', header: 'How it is paid', type: 'enum', options: picks(BASIS) },
  { field: 'uses', header: 'Pay revisions', type: 'number' },
];

const schemeColumns = (rules: Rules): DataColumn<Scheme>[] => {
  const names = (all: Rules['countries'], chosen: string[]) => all.filter((o) => chosen.includes(o.value)).map((o) => o.label).join(', ');
  const money = (n: number) => formatMoney(n, rules.currency);
  return [
    { field: 'share', header: 'Shares', value: (d) => shareText(d, money) },
    { field: 'base', header: 'Of', value: (d) => (d.base === 'lines' ? d.lines.join(', ') : BASE[d.base]) },
    { field: 'ceiling', header: 'Wages up to', type: 'number', render: (d) => (d.ceiling === null ? 'All' : money(d.ceiling)) },
    { field: 'for', header: 'For', value: (d) => [names(rules.countries, d.countries), names(rules.employmentTypes, d.employmentTypes), d.limit !== null && `wages to ${money(d.limit)}`].filter(Boolean).join(' · ') || 'Everyone' },
    { field: 'when', header: 'Months', value: (d) => [d.from && `from ${d.from}`, d.until && `until ${d.until}`].filter(Boolean).join(' ') || 'Always' },
    { field: 'beforeTax', header: 'Before tax', type: 'boolean', hidden: true },
  ];
};

const tableColumns: DataColumn<TaxTable>[] = [
  { field: 'year', header: 'Tax year from', value: (t) => String(t.year) },
  { field: 'slabs', header: 'Slabs', type: 'number', value: (t) => t.slabs.length },
  { field: 'standardDeduction', header: 'Taken off first', type: 'number', render: (t) => formatMoney(t.standardDeduction) },
];

/** How income tax is withheld from everybody's salary. */
function TaxForm({ org, rules, reload }: TabProps) {
  const { tax } = rules;
  const form = useSchemaForm(taxSchema, {
    defaultValues: { ...tax, percent: typed(tax.percent), startMonth: String(tax.startMonth) },
    onSubmit: async (values) => {
      await saveRule(org, 'tax', 'rule', rules.version, values);
      notifySuccess('Saved.');
      reload();
    },
  });
  const mode = form.watch('mode');
  const tables = [...new Set(rules.taxTables.filter((t) => t.active).map((t) => t.name))];
  return (
    <Card title="Income tax">
      <Form form={form}>
        <FormSelect name="mode" label="How it is withheld" options={picks(MODE)} hint="By tax table, the tax of the whole year is shared over the months that are left of it." />
        {mode === 'flat' && <FormNumber name="percent" label="Percent of the taxable pay" slotProps={{ htmlInput: { step: 'any', min: 0, max: 100 } }} />}
        {mode === 'slabs' && <FormSelect name="regime" label="Table for everyone" options={asChoices(tables)} hint={tables.length ? 'Someone can choose another one on their own page.' : 'Add a tax table first.'} />}
        <Row>
          <FormText name="label" label="Name on the payslip" required />
          <FormSelect name="startMonth" label="The tax year starts in" options={MONTHS.map((label, i) => ({ value: String(i + 1), label }))} />
        </Row>
        <FormSelect name="rounding" label="Rounded" options={picks(ROUNDING)} />
        <FormSubmit>Save income tax</FormSubmit>
      </Form>
    </Card>
  );
}

/** A made-up salary, to see what the rules take from it. */
function TryIt({ org, rules }: Pick<TabProps, 'org' | 'rules'>) {
  const [out, setOut] = useState<Tried | null>(null);
  const form = useSchemaForm(trySchema, {
    defaultValues: { month: rules.month, gross: '', basic: '', country: '', employmentType: '', regime: '', taxExempt: false },
    onSubmit: async (values) => setOut(await hrPost<Tried>(org, 'pay-rules/try', values)),
  });
  const money = (n: number | null) => formatMoney(n, rules.currency);
  return (
    <Stack spacing={1.5}>
      <Card title="Try the rules">
        <Form form={form}>
          <Typography variant="body2" color="text.secondary">Nothing is saved. The year’s tax is worked out as if every month were paid the same.</Typography>
          <Row><FormMoney name="gross" label="Gross pay a month" required /><FormMoney name="basic" label="Of which basic" hint="Empty: all of it." /></Row>
          <Row>
            <FormText name="month" label="Month" placeholder="YYYY-MM" required />
            <FormSelect name="regime" label="Tax table" none="The usual one" options={asChoices([...new Set(rules.taxTables.map((t) => t.name))])} />
          </Row>
          <Row>
            <FormSelect name="country" label="Country" none="Any" options={rules.countries} />
            <FormSelect name="employmentType" label="Employment type" none="Any" options={rules.employmentTypes} />
          </Row>
          <FormSwitch name="taxExempt" label="Pays no income tax" />
          <FormSubmit busyLabel="Working it out…">Work it out</FormSubmit>
        </Form>
      </Card>
      {out && (
        <Card title="Result">
          <Stack spacing={1.5} role="status">
            {out.noTable && <Alert severity="warning">There is no tax table for the tax year from {out.taxYear}, so no income tax is withheld.</Alert>}
            <Amounts title="From the employee" items={[...out.deductions.filter((d) => d.employee > 0).map((d) => ({ label: d.name, amount: d.employee, note: d.note })), { label: out.taxLabel, amount: out.tax, note: out.taxNote }]} total={['Net pay', out.net]} />
            <Amounts title="From the employer" items={out.deductions.filter((d) => d.employer > 0).map((d) => ({ label: d.name, amount: d.employer, note: d.note }))} total={['Employer’s share', out.employer]} />
            <KeyValues columns={3} items={[['Taxable pay', money(out.taxable)], ['Income of the tax year', out.yearIncome === null ? '' : money(out.yearIncome)], ['Tax of the year', out.yearTax === null ? '' : money(out.yearTax)]]} />
          </Stack>
        </Card>
      )}
    </Stack>
  );
}

/** Offered while an organization in India has no deduction and no tax table: the usual ones, to correct. */
function Starter({ org, rules, reload }: TabProps) {
  const confirm = useConfirm();
  const fill = async () => {
    const sure = await confirm({
      title: 'Start from the usual rules of India?',
      message: `This adds the income tax tables of the new and the old regime, provident fund and state insurance, all in use, and professional tax, switched off because each state has its own. The figures are those of the tax year from April ${rules.starter}. Check them with your accountant: the surcharge on high incomes and the relief just above the rebate are not in them.`,
      confirmLabel: 'Add them',
    });
    if (!sure) return;
    try {
      await startRules(org, rules.version);
      notifySuccess('The usual rules are added. Check the figures before you prepare a payroll.');
      reload();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  return (
    <Alert severity="info" action={<Button color="inherit" size="small" onClick={() => void fill()}>Start from India’s</Button>}>
      You have no deductions and no income tax yet. You can start from the usual ones of India and correct them.
    </Alert>
  );
}

const Log = ({ rules }: Pick<TabProps, 'rules'>) => (
  <Card title="Changes">
    {rules.log.length === 0 ? <Typography variant="body2" color="text.secondary">Nobody changed the rules yet.</Typography>
      : rules.log.map((l, i) => <Typography key={i} variant="body2"><strong>{l.what}</strong> · {l.by}, {formatDateTime(l.at)}</Typography>)}
  </Card>
);

export function PayRules({ title }: Readonly<{ title: string }>) {
  const { org, canAct } = useHr();
  const state = useApi<Rules>(canAct ? hrApi(org, 'pay-rules') : null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={canAct ? 'How people are paid, what is taken from their pay and how income tax is withheld. Check the rates with your accountant.' : undefined} />
      {canAct ? (
        <Loaded state={state}>
          {(rules) => {
            const tab = { org, rules, reload: state.reload };
            return (
              <Stack spacing={2}>
                {rules.starter !== null && <Starter {...tab} />}
                <UrlTabs label={title} items={[
                  { value: 'types', label: 'Pay types', content: (
                    <Stack spacing={2}>
                      <RuleList {...tab} part="pay-types" title="Pay types" one="pay type" about="The ways someone can be paid. A pay revision has one of them." rows={rules.payTypes} columns={typeColumns} dialog={PayTypeDialog} />
                      <Marks key={rules.version} {...tab} />
              </Stack>
                ) },
                { value: 'deductions', label: 'Deductions', content: <RuleList {...tab} part="deductions" title="Deductions" one="deduction" about="What comes off every salary by rule, such as social security: the employee’s share and the employer’s." rows={rules.deductions} columns={schemeColumns(rules)} dialog={SchemeDialog} /> },
                { value: 'tax', label: 'Income tax', content: (
                  <Stack spacing={2}>
                    <TaxForm key={rules.version} {...tab} />
                    <RuleList {...tab} part="tax-tables" title="Tax tables" one="tax table" about="One table for each tax year. Copy last year’s and change what is new." rows={rules.taxTables} columns={tableColumns} dialog={TableDialog}
                      nameOf={(t) => `${t.name} ${t.year}`} copy={(t) => ({ ...t, id: '', year: t.year + 1 })} />
                  </Stack>
                ) },
                { value: 'try', label: 'Try it', content: <TryIt org={org} rules={rules} /> },
                { value: 'log', label: 'Changes', content: <Log rules={rules} /> },
              ]} />
              </Stack>
            );
          }}
        </Loaded>
      ) : <NoAccess />}
    </Stack>
  );
}
