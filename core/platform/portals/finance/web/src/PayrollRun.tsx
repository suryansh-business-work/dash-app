/**
 * One payroll run: its figures, who decided what, and every salary with where its payment stands. Once the run is
 * released Finance marks salaries sent to the bank, paid, failed or held, many at a time; the run is paid when
 * nothing is left but held ones. The amounts are shown to owners and admins only.
 */
import {
  DataTable, DetailDrawer, formatDate, formatDateTime, formatMoney, FormDialog, FormText, KeyValues, notifySuccess, notifyWarning, PanelSection, Stat, StatusChip, useApi, usePortal, useSchemaForm,
  type BulkAction, type DataColumn, type PortalRecord,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useMemo, useState } from 'react';
import { num, payrollPath, payRun, stepSalaries, str, type PayrollPage, type Salary, type SalaryOutcome, type SalaryStatus } from './api.ts';
import { Loading, Problem, Status, useManager } from './common.tsx';
import { SalaryDrawer } from './SalaryDrawer.tsx';
import { salaryStepSchema } from './schemas.ts';

type Step = { outcome: SalaryOutcome; label: string; from: SalaryStatus[]; title: string; needs?: 'reference' | 'note'; destructive?: boolean };
/** What Finance can write down for salaries, and the states each starts from. */
export const SALARY_STEPS: Step[] = [
  { outcome: 'processing', label: 'Sent to the bank', from: ['waiting', 'failed'], title: 'Mark as sent to the bank' },
  { outcome: 'paid', label: 'Mark paid', from: ['waiting', 'processing', 'failed'], title: 'Mark as paid', needs: 'reference' },
  { outcome: 'failed', label: 'Mark failed', from: ['waiting', 'processing', 'paid'], title: 'Mark as failed', needs: 'note', destructive: true },
  { outcome: 'hold', label: 'Hold', from: ['waiting', 'failed'], title: 'Hold', needs: 'note' },
  { outcome: 'release', label: 'Pay a held one', from: ['held'], title: 'Pay after all' },
];
const TOTALS: Array<[SalaryStatus, string]> = [['waiting', 'To pay'], ['processing', 'At the bank'], ['paid', 'Paid'], ['failed', 'Failed'], ['held', 'Held']];
const people = (n: number) => `${n} ${n === 1 ? 'person' : 'people'}`;
/** "Asha Rao: Account closed" for each salary the server left out. */
export const skippedText = (skipped: Array<{ employee: string; why: string }>) => skipped.map((s) => [s.employee, s.why].filter(Boolean).join(': ')).join(' ');

export function PayrollRunDrawer({ id, onClose, onAct, onChange }: Readonly<{ id: string; onClose: () => void; onAct: (run: PortalRecord, kind: 'release' | 'return') => void; onChange: () => void }>) {
  const { org, session } = usePortal();
  const manager = useManager();
  const loaded = useApi<PayrollPage>(payrollPath(org.slug, id));
  const [step, setStep] = useState<{ step: Step; salaries: Salary[] } | null>(null);
  const [whole, setWhole] = useState(false);
  const [salary, setSalary] = useState<Salary | null>(null);
  const d = loaded.data;
  const v = d?.run.values ?? {};
  const status = str(v.status);
  const going = manager && (status === 'released' || status === 'completed');
  const changed = () => {
    loaded.reload();
    onChange();
  };
  const columns = useMemo<DataColumn<Salary>[]>(() => {
    const word = (field: string, header: string, more: Partial<DataColumn<Salary>> = {}): DataColumn<Salary> => ({ field, header, value: (r) => r.values[field], ...more });
    const money = (field: 'gross' | 'deductions' | 'net' | 'employer', header: string, hidden = false): DataColumn<Salary> => ({ field, header, hidden, type: 'number', value: (r) => r.pay?.[field] ?? null, render: (r) => formatMoney(r.pay?.[field]) });
    return [
      word('employee', 'Employee', { hideable: false }), word('employeeCode', 'Code', { hidden: true }), word('department', 'Department'),
      ...(d?.money ? [money('gross', 'Gross', true), money('deductions', 'Deductions', true), money('net', 'Net pay'), money('employer', 'Employer cost', true)] : []),
      word('status', 'Status', { type: 'enum', options: TOTALS.map(([value, label]) => ({ value, label })), render: (r) => <Status value={r.values.status} /> }),
      { field: 'why', header: 'Reference or reason', sortable: false, filterable: false, value: (r) => str(r.values[{ held: 'holdReason', failed: 'error' }[str(r.values.status)] ?? 'reference']) || '—' },
    ];
  }, [d?.money]);
  const actions: BulkAction<Salary>[] = going
    ? SALARY_STEPS.map((s) => ({
      id: s.outcome, label: s.label, destructive: s.destructive, scopes: ['rows'], keepSelection: true,
      run: (selection) => {
        const rows = (selection as { rows: Salary[] }).rows.filter((r) => s.from.includes(str(r.values.status) as SalaryStatus));
        if (rows.length === 0) throw new Error(`None of these can take “${s.label}” where they stand.`);
        setStep({ step: s, salaries: rows });
      },
    }))
    : [];
  const mine = str(v.approvedBy).toLowerCase() === session.user.email.toLowerCase();
  return (
    <DetailDrawer
      open onClose={onClose} width="md" title={d ? `Payroll for ${str(v.month)}` : 'Payroll run'} subtitle={d && people(num(v.employees) ?? 0)} actions={d && <Status value={status} />}
      footer={d && manager && (
        <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
          {status === 'awaiting-release' && <Button size="small" variant="contained" color="inherit" onClick={() => onAct(d.run, 'release')}>Release</Button>}
          {status === 'awaiting-release' && <Button size="small" color="inherit" onClick={() => onAct(d.run, 'return')}>Send back</Button>}
          {status === 'released' && d.salaries.length === 0 && <Button size="small" variant="contained" color="inherit" onClick={() => setWhole(true)}>Mark the whole run paid</Button>}
        </Stack>
      )}
    >
      {!d ? (loaded.error ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />) : (
        <Stack spacing={2}>
          {status === 'awaiting-release' && mine && <Alert severity="info">You approved this run in HR, so another owner or admin should release it.</Alert>}
          {status === 'awaiting-release' && <Alert severity="info">Release the run to start paying its salaries.</Alert>}
          {str(v.returnNote) && status === 'returned' && <Alert severity="warning">{`Sent back by ${str(v.returnedBy)}: ${str(v.returnNote)}`}</Alert>}
          {status === 'withdrawn' && <Alert severity="info">{`HR took this run back${str(v.returnNote) && `: ${str(v.returnNote)}`}. It waits here again once HR approves it.`}</Alert>}
          <KeyValues items={[
            ['Gross', formatMoney(num(v.gross))], ['Deductions', formatMoney(num(v.deductions))], ['Net pay', formatMoney(num(v.net))], ['Employer cost', formatMoney(num(v.employer))],
            ['Pay on', str(v.payOn) && formatDate(str(v.payOn))], ['Approved in HR by', str(v.approvedBy)],
            ['Released by', [str(v.releasedBy), str(v.releasedAt) && formatDateTime(str(v.releasedAt))].filter(Boolean).join(', ')], ['Release note', str(v.releaseNote)],
            ['Paid', [str(v.completedBy), str(v.completedAt) && formatDateTime(str(v.completedAt))].filter(Boolean).join(', ')], ['Bank reference', str(v.paymentReference)],
          ]} />
          <PanelSection title="Salaries">
            <Stack spacing={1.5}>
              {d.salaries.length > 0 && (
                <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(130px, 1fr))' }}>
                  {TOTALS.map(([key, label]) => {
                    const t = d.totals[key];
                    return <Stat key={key} label={label} value={d.money ? formatMoney(t.net) : t.count} hint={d.money ? people(t.count) : undefined} />;
                  })}
                </Box>
              )}
              {!d.money && <Alert severity="info">Only an owner or admin sees what each person is paid.</Alert>}
              <DataTable
                tableId="finance.payroll-run" ariaLabel="Salaries of the run" columns={columns} rows={d.salaries} getRowId={(r) => r.id} rowLabel={(r) => str(r.values.employee)}
                bulkActions={actions} onRowClick={setSalary} defaultPageSize={50} defaultSort={{ field: 'employee', dir: 'asc' }} savedViews={false} searchPlaceholder="Search people"
                emptyText="HR sent no salary lines for this run. It can be marked paid as a whole."
              />
            </Stack>
          </PanelSection>
        </Stack>
      )}
      {step && <StepDialog run={id} step={step.step} salaries={step.salaries} money={d!.money} onClose={() => setStep(null)} onDone={() => { setStep(null); changed(); }} />}
      {whole && <WholeDialog run={d!.run} onClose={() => setWhole(false)} onDone={() => { setWhole(false); changed(); }} />}
      {salary && <SalaryDrawer salary={salary} onClose={() => setSalary(null)} />}
    </DetailDrawer>
  );
}

function StepDialog({ run, step, salaries, money, onClose, onDone }: Readonly<{ run: string; step: Step; salaries: Salary[]; money: boolean; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  // In whole minor units, so the sum on screen is the sum the bank gets.
  const total = salaries.reduce((sum, s) => sum + Math.round((s.pay?.net ?? 0) * 100), 0) / 100;
  const form = useSchemaForm(salaryStepSchema(step.needs), {
    defaultValues: { reference: '', note: '' },
    onSubmit: async (values) => {
      // The server takes 200 at a time.
      let done = 0;
      const skipped: Array<{ employee: string; why: string }> = [];
      for (let at = 0; at < salaries.length; at += 200) {
        const answer = await stepSalaries(org.slug, run, { ids: salaries.slice(at, at + 200).map((s) => s.id), outcome: step.outcome, ...values });
        done += answer.done;
        skipped.push(...answer.skipped);
      }
      if (skipped.length) notifyWarning(`${people(done)} updated. Left out: ${skippedText(skipped)}`);
      else notifySuccess(`${people(done)} updated.`);
      onDone();
    },
  });
  return (
    <FormDialog
      form={form} title={`${step.title}: ${people(salaries.length)}`} description={`${money ? `${formatMoney(total)} in all. ` : ''}This writes down what happened. The money itself moves at your bank.`}
      submitLabel={step.label} danger={step.destructive} onClose={onClose}
    >
      <StatusChip label={salaries.slice(0, 5).map((s) => str(s.values.employee)).join(', ') + (salaries.length > 5 ? ` and ${salaries.length - 5} more` : '')} />
      {step.needs === 'reference' && <FormText name="reference" label="Bank reference" />}
      {step.needs === 'note' && <FormText name="note" label={step.outcome === 'hold' ? 'Why it is held' : 'What went wrong'} multiline minRows={2} />}
    </FormDialog>
  );
}

function WholeDialog({ run, onClose, onDone }: Readonly<{ run: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(salaryStepSchema('reference'), {
    defaultValues: { reference: '' },
    onSubmit: async ({ reference }) => {
      await payRun(org.slug, run.id, reference);
      notifySuccess('The run is marked paid.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Mark payroll for ${str(run.values.month)} paid`} description={`Net pay ${formatMoney(num(run.values.net))} for ${people(num(run.values.employees) ?? 0)}.`} submitLabel="Mark paid" onClose={onClose}>
      <FormText name="reference" label="Bank reference" />
    </FormDialog>
  );
}
