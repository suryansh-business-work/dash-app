/** The pay form: when it starts, its lines (label, type, monthly amount, target-linked) and the month's totals under them. */
import { FormCheckbox, FormDate, formatMoney, FormMoney, FormNumber, FormRows, FormSelect, FormText, useApi, useFormScope } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { hrApi, type CompTotals } from '../api.ts';
import { Row, useHr } from '../common.tsx';
import { LINE_KIND, PAY_REASON, picks } from '../labels.ts';
import { BASIS, type PayRules } from '../payrules/rules.ts';
import { byRate, EMPLOYEE_LIMITS, emptyLine, payTotals } from './schemas.ts';
import { applySalaryTemplate, fromTemplate, needsCtc, type TemplateLine } from './template.ts';

export function Totals({ totals }: Readonly<{ totals: CompTotals }>) {
  const rows: Array<[string, number]> = [
    ['Fixed gross', totals.fixed], ['Target-linked', totals.variable], ['Gross / month', totals.gross], ['Deductions', totals.deductions],
    ['Net / month', totals.net], ['Employer cost', totals.employer], ['Annual CTC', totals.annualCtc],
  ];
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', sm: 'repeat(4, 1fr)' }, gap: 1 }} aria-label="Pay totals">
      {rows.map(([l, v]) => (
        <Box key={l}>
          <Typography variant="caption" color="text.secondary">{l}</Typography>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{formatMoney(v)}</Typography>
        </Box>
      ))}
    </Box>
  );
}

/** Fills the lines in from the salary template, worked out from an annual CTC when it has lines that need one. */
function Template({ template, lines }: Readonly<{ template: TemplateLine[]; lines: string }>) {
  const { getValues, setValue, setError, clearErrors } = useFormScope();
  const ctc = 'annualCtc';
  const apply = () => {
    if (!needsCtc(template)) { setValue(lines, fromTemplate(template)); return; }
    const annual = Number(getValues(ctc));
    if (!(annual > 0) || annual > EMPLOYEE_LIMITS.amountMax * 12) { setError(ctc, { message: 'Enter what they cost a year, above zero.' }); return; }
    const made = applySalaryTemplate(annual, template);
    setValue(lines, made.lines);
    clearErrors(ctc);
    if (made.over) setError(ctc, { message: 'The template’s lines come to more than this CTC. Check them.' });
  };
  return (
    <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: 'start' }}>
      {needsCtc(template) && <FormNumber name={ctc} label="Annual CTC" hint="The template works the pay lines out from it." />}
      <Button variant="outlined" color="inherit" sx={{ flexShrink: 0 }} onClick={apply}>Apply salary template</Button>
    </Stack>
  );
}

/** How they are paid, from the organization's pay types: a rate for an hour or a day, or the pay lines of a month. */
function PayTypeFields({ at }: Readonly<{ at: string }>) {
  const { org } = useHr();
  const { watch, setValue } = useFormScope();
  const types = useApi<PayRules>(hrApi(org, 'pay-rules')).data?.payTypes ?? [];
  const chosen = String(watch(`${at}payType`));
  const basis = types.find((t) => t.id === chosen)?.basis;
  const offered = types.filter((t) => t.active || t.id === chosen);
  return (
    <>
      {offered.length > 0 && (
        <FormSelect name={`${at}payType`} label="Pay type" none="The usual monthly salary" options={offered.map((t) => ({ value: t.id, label: t.name }))} hint={basis && `${BASIS[basis]}.`}
          onChange={(id) => setValue(`${at}basis`, types.find((t) => t.id === id)?.basis ?? '')} />
      )}
      {byRate(watch(`${at}basis`)) && <FormMoney name={`${at}rate`} label={watch(`${at}basis`) === 'day' ? 'Rate for a day' : 'Rate for an hour'} required hint="Payroll pays it for the time worked." />}
    </>
  );
}

/** `at` is where the form keeps the pay ("compensation." in the hire, which needs no reason but may choose the currency). */
export function PayFields({ at = '', template = [] }: Readonly<{ at?: string; template?: TemplateLine[] }>) {
  const { watch } = useFormScope();
  const lines = `${at}lines`;
  return (
    <>
      <Row>
        <FormDate name={`${at}effectiveFrom`} label="Effective from" hint="One revision per day. A future date starts later." required />
        {at ? <FormText name={`${at}currency`} label="Currency" /> : <FormSelect name="reason" label="Reason" options={picks(PAY_REASON)} />}
      </Row>
      <PayTypeFields at={at} />
      {!byRate(watch(`${at}basis`)) && <Monthly lines={lines} template={template} />}
      <FormText name={`${at}note`} label="Note" multiline minRows={2} />
    </>
  );
}

function Monthly({ lines, template }: Readonly<{ lines: string; template: TemplateLine[] }>) {
  const { watch, setValue } = useFormScope();
  return (
    <>
      {template.length > 0 && <Template template={template} lines={lines} />}
      <FormRows name={lines} label="Pay lines" rowTitle={(_, index) => `Pay line ${index + 1}`} newRow={emptyLine} addLabel="Add pay line" max={EMPLOYEE_LIMITS.componentsMax}>
        {(nameOf) => (
          <Stack spacing={1.5}>
            <Row>
              <FormText name={nameOf('label')} label="Pay line" />
              <FormSelect name={nameOf('kind')} label="Type" options={picks(LINE_KIND)} onChange={(kind) => { if (kind !== 'earning') setValue(nameOf('targetLinked'), false); }} />
            </Row>
            <Row>
              <FormNumber name={nameOf('amount')} label="Monthly amount" />
              <FormCheckbox name={nameOf('targetLinked')} label="Linked to targets" disabled={watch(nameOf('kind')) !== 'earning'} />
            </Row>
          </Stack>
        )}
      </FormRows>
      <Totals totals={payTotals(watch(lines))} />
    </>
  );
}
