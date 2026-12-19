/** One salary of a run: days paid, the breakdown, one-off adjustments, holds and the payslip preview. */
import { errorMessage, formatDateTime, FormCheckbox, FormDialog, formatMoney, FormMoney, FormNumber, FormSelect, FormText, KeyValues, useSchemaForm } from '@dashapp/platform-ui';
import Close from '@mui/icons-material/Close';
import Delete from '@mui/icons-material/DeleteOutlined';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Divider from '@mui/material/Divider';
import Drawer from '@mui/material/Drawer';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { hrDelete, hrPost, num, parseJson, text, type Adjustment, type BreakdownLine, type Rec, type Workings } from '../api.ts';
import { Row } from '../common.tsx';
import { NoteDialog } from '../NoteDialog.tsx';
import { Amounts, IssueChips } from './parts.tsx';
import { Payslip } from './Payslip.tsx';
import { byRate } from '../people/schemas.ts';
import { typed } from '../payrules/rules.ts';
import { adjustmentSchema, unitsSchema } from './schemas.ts';

type Props = Readonly<{ org: string; run: Rec; line: Rec; onClose: () => void; onChanged: () => void }>;

export function LineDrawer({ org, run, line, onClose, onChanged }: Props) {
  const editable = run.values.status === 'draft';
  const [dialog, setDialog] = useState<'adjust' | 'hold' | 'payslip' | 'units' | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const breakdown = parseJson<BreakdownLine[]>(line.values.breakdown, []);
  const adjustments = parseJson<Adjustment[]>(line.values.adjustments, []);
  const work = parseJson<Workings>(line.values.workings, {});
  const timed = byRate(work.basis) || num(line, 'units') !== null;
  const path = `payroll/lines/${encodeURIComponent(line.id)}`;
  const run$ = async (action: () => Promise<unknown>) => {
    setProblem(null);
    try {
      await action();
      onChanged();
    } catch (err) {
      setProblem(errorMessage(err));
    }
  };
  const variable = (b: BreakdownLine) => (b.targetLinked && typeof b.percent === 'number' ? `${b.percent}% of target` : b.note);

  return (
    <Drawer anchor="right" open onClose={onClose} slotProps={{ paper: { sx: { width: { xs: '100%', sm: 460 }, p: 2 } } }}>
      <Stack spacing={1.5} role="dialog" aria-label={`Salary of ${text(line, 'employeeName')}`}>
        <Stack direction="row" sx={{ alignItems: 'center' }}>
          <Typography variant="h2" sx={{ flexGrow: 1 }}>{text(line, 'employeeName')}</Typography>
          <IconButton aria-label="Close" onClick={onClose}><Close /></IconButton>
        </Stack>
        <IssueChips line={line} />
        {line.values.held === true && <Alert severity="warning">On hold: {text(line, 'holdReason')}</Alert>}
        {line.values.payStatus === 'failed' && <Alert severity="error">Finance could not pay it: {text(line, 'payNote') || 'no reason given.'}</Alert>}
        {text(line, 'paidAt') && <Typography variant="body2">Paid {[formatDateTime(text(line, 'paidAt')), text(line, 'payReference')].filter(Boolean).join(' · ')}</Typography>}
        <Typography variant="body2" color="text.secondary">
          {num(line, 'payableDays') ?? 0} of {num(line, 'daysInMonth') ?? 0} days paid, {num(line, 'lopDays') ?? 0} unpaid
        </Typography>
        {timed && (
          <Typography variant="body2" color="text.secondary">
            {[text(line, 'payType'), `${num(line, 'units') ?? 0} ${work.basis === 'day' ? 'days' : 'hours'} worked`, typeof work.typed === 'number' ? 'entered by HR' : 'from attendance'].filter(Boolean).join(' · ')}
          </Typography>
        )}
        <Divider />
        <Amounts title="Earnings" items={breakdown.filter((b) => b.kind === 'earning').map((b) => ({ label: b.label, amount: b.amount, note: variable(b) }))} />
        <Amounts title="Deductions" items={breakdown.filter((b) => b.kind === 'deduction').map((b) => ({ label: b.label, amount: b.amount, note: b.note }))} />
        <Amounts title="Employer contributions" items={breakdown.filter((b) => b.kind === 'employer').map((b) => ({ label: b.label, amount: b.amount, note: b.note }))} total={['Total employer cost', num(line, 'employer') ?? 0]} />
        <Divider />
        <Box>
          <Typography variant="subtitle2">Adjustments</Typography>
          {adjustments.length === 0 ? <Typography variant="body2" color="text.secondary">No one-off adjustments.</Typography> : adjustments.map((a, index) => (
            <Stack key={index} direction="row" sx={{ alignItems: 'center' }}>
              <Typography variant="body2" sx={{ flexGrow: 1 }}>
                {a.label}: {a.kind === 'earning' ? '+' : '-'}{formatMoney(a.amount)}{a.taxFree ? ' · tax-free' : ''}{a.note ? ` · ${a.note}` : ''}
              </Typography>
              {editable && <IconButton size="small" aria-label={`Remove the adjustment ${a.label}`} onClick={() => void run$(() => hrDelete(org, `${path}/adjustments/${index}`))}><Delete fontSize="small" /></IconButton>}
            </Stack>
          ))}
        </Box>
        <Divider />
        <Amounts title="Totals" items={[{ label: 'Gross pay', amount: num(line, 'gross') ?? 0 }, { label: 'Total deductions', amount: num(line, 'deductions') ?? 0 }]} total={['Net pay', num(line, 'net') ?? 0]} />
        {num(line, 'tax') !== null && (
          <KeyValues items={[
            ['Taxable pay', formatMoney(num(line, 'taxable'))], ['Income tax', formatMoney(num(line, 'tax'))],
            ...(typeof work.yearTax === 'number' ? [
              [`Income, tax year from ${work.taxYear}`, formatMoney(work.yearIncome)], ['Tax of that year', formatMoney(work.yearTax)], ['Withheld before', formatMoney(work.withheld)], ['Months left', work.monthsLeft],
            ] as Array<[string, string | number]> : []),
          ]} />
        )}
        {problem && <Alert severity="error">{problem}</Alert>}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {editable && <Button variant="outlined" color="inherit" onClick={() => setDialog('adjust')}>Add adjustment</Button>}
          {editable && timed && <Button variant="outlined" color="inherit" onClick={() => setDialog('units')}>Enter time worked</Button>}
          {editable && (line.values.held === true
            ? <Button variant="outlined" color="inherit" onClick={() => void run$(() => hrPost(org, `${path}/unhold`))}>Release hold</Button>
            : <Button variant="outlined" color="warning" onClick={() => setDialog('hold')}>Hold salary</Button>)}
          <Button variant="outlined" color="inherit" onClick={() => setDialog('payslip')}>Preview payslip</Button>
        </Stack>
      </Stack>
      {dialog === 'adjust' && <AdjustmentDialog org={org} line={line} onClose={() => setDialog(null)} onDone={() => { setDialog(null); onChanged(); }} />}
      {dialog === 'units' && <UnitsDialog org={org} line={line} work={work} onClose={() => setDialog(null)} onDone={() => { setDialog(null); onChanged(); }} />}
      {dialog === 'hold' && <HoldDialog org={org} line={line} onClose={() => setDialog(null)} onDone={() => { setDialog(null); onChanged(); }} />}
      {dialog === 'payslip' && <Payslip line={line} onClose={() => setDialog(null)} />}
    </Drawer>
  );
}

type DialogProps = Readonly<{ org: string; line: Rec; onClose: () => void; onDone: () => void }>;

const KINDS = [{ value: 'earning', label: 'Earning' }, { value: 'deduction', label: 'Deduction' }];

export function AdjustmentDialog({ org, line, onClose, onDone }: DialogProps) {
  const form = useSchemaForm(adjustmentSchema, {
    defaultValues: { label: '', kind: 'earning', amount: '', taxFree: false, note: '' },
    onSubmit: async (values) => {
      await hrPost(org, `payroll/lines/${encodeURIComponent(line.id)}/adjustments`, values);
      onDone();
    },
  });
  return (
    <FormDialog title="Add adjustment" submitLabel="Add" form={form} onClose={onClose}>
      <FormText name="label" label="Label" hint="What the payslip calls it, for example Festival bonus." />
      <Row>
        <FormSelect name="kind" label="Type" options={KINDS} />
        <FormMoney name="amount" label="Amount" />
      </Row>
      {form.watch('kind') === 'earning' && <FormCheckbox name="taxFree" label="Paid without tax and deductions" hint="Such as money they spent and get back." />}
      <FormText name="note" label="Note (optional)" multiline minRows={2} />
    </FormDialog>
  );
}

function UnitsDialog({ org, line, work, onClose, onDone }: DialogProps & Readonly<{ work: Workings }>) {
  const form = useSchemaForm(unitsSchema, {
    defaultValues: { units: typed(work.typed) },
    onSubmit: async (values) => {
      await hrPost(org, `payroll/lines/${encodeURIComponent(line.id)}/units`, values);
      onDone();
    },
  });
  return (
    <FormDialog title={`Time worked by ${text(line, 'employeeName')}`} form={form} onClose={onClose}>
      <FormNumber name="units" label={work.basis === 'day' ? 'Days in this month' : 'Hours in this month'} hint="Empty: what their attendance says." slotProps={{ htmlInput: { step: 0.25, min: 0 } }} />
    </FormDialog>
  );
}

export function HoldDialog({ org, line, ...dialog }: DialogProps) {
  return (
    <NoteDialog
      {...dialog} title={`Hold the salary of ${text(line, 'employeeName')}`} description="A held salary is left out of the payout and its payslip is not published."
      submitLabel="Hold salary" label="Reason" why="Say why this salary is held"
      send={(reason) => hrPost(org, `payroll/lines/${encodeURIComponent(line.id)}/hold`, { reason })}
    />
  );
}
