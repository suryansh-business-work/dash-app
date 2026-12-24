/** HR settings: employee codes, new-hire defaults, the working week, the leave year, the pay calendar and the salary template. */
import {
  Card, Form, FormAutocomplete, FormCheckbox, FormCheckboxes, FormNumber, FormRows, FormSelect, FormSubmit, FormText, notifySuccess, SectionHeader, sectionPath, useApi, useChoices, useSchemaForm,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Link as RouterLink } from 'react-router-dom';
import { hrApi, hrPut, parseJson, text, type Rec } from '../api.ts';
import { Loaded, NoAccess, Row, useHr } from '../common.tsx';
import { LINE_KIND, MONTHS, PAY_TIMING, WEEKDAYS, picks } from '../labels.ts';
import { CALC, type TemplateLine } from '../people/template.ts';
import { ZONES } from '../setup/lists.ts';
import { SETTINGS_LIMITS as S, settingsSchema, toLine } from './schemas.ts';

export function Settings({ title }: Readonly<{ title: string }>) {
  const { org, canAct } = useHr();
  const state = useApi<{ settings: Rec }>(canAct ? hrApi(org, 'settings') : null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Employee codes, defaults for new hires, the working week, the leave year and the pay calendar." />
      {canAct ? (
        <Loaded state={state}>{(data) => <SettingsForm key={data.settings.version} org={org} settings={data.settings} onSaved={state.reload} />}</Loaded>
      ) : <NoAccess />}
    </Stack>
  );
}

const LINE = { label: '', kind: 'earning', calc: 'fixed', amount: '', targetLinked: false };

/** The form's values from the stored record. */
function settingsValues(rec: Rec) {
  const n = (key: string, fallback: number | '' = '') => String(typeof rec.values[key] === 'number' ? rec.values[key] : fallback);
  const picked = (key: string) => (Array.isArray(rec.values[key]) ? (rec.values[key] as string[]) : []);
  return {
    codePrefix: text(rec, 'codePrefix') || 'EMP', codeDigits: n('codeDigits', 4), nextCode: n('nextCode', 1),
    defaultNoticeDays: n('defaultNoticeDays', 30), probationMonths: n('probationMonths', 6),
    weeklyOffDays: picked('weeklyOffDays'), staffPolicies: picked('staffPolicies'),
    hoursPerDay: n('hoursPerDay'), country: text(rec, 'country'), timeZone: text(rec, 'timeZone'),
    leaveYearStartMonth: text(rec, 'leaveYearStartMonth') || '1', backdateDays: n('backdateDays', 30), trackingStartYear: n('trackingStartYear'),
    payslipAddress: text(rec, 'payslipAddress'), payslipContact: text(rec, 'payslipContact'),
    payTiming: text(rec, 'payTiming') || 'same-month', payDay: n('payDay', 30), draftLeadDays: n('draftLeadDays', 5), runFromDay: n('runFromDay'),
    autoDraft: rec.values.autoDraft === true, managerDecides: rec.values.managerDecides === true, emailPayslips: rec.values.emailPayslips === true,
    targetReminders: rec.values.targetReminders !== false, targetRemindBefore: n('targetRemindBefore', 3), targetRemindAfter: n('targetRemindAfter', 3),
    salaryTemplate: parseJson<TemplateLine[]>(rec.values.salaryTemplate, []).map((l) => ({
      ...LINE, label: l.label, kind: l.kind, calc: l.calc ?? 'fixed', amount: l.amount ? String(l.amount) : '', targetLinked: l.targetLinked === true,
    })),
  };
}


function SettingsForm({ org, settings, onSaved }: Readonly<{ org: string; settings: Rec; onSaved: () => void }>) {
  const countries = useChoices('settings', 'country');
  const policies = useChoices('settings', 'staffPolicies');
  const form = useSchemaForm(settingsSchema, {
    defaultValues: settingsValues(settings),
    onSubmit: async ({ salaryTemplate, ...values }) => {
      await hrPut(org, 'settings', { values: { ...values, salaryTemplate: JSON.stringify(salaryTemplate.map(toLine)) } });
      notifySuccess('Settings saved.');
      onSaved();
    },
  });
  const now = form.watch();
  const zones = now.timeZone && !ZONES.some((z) => z.value === now.timeZone) ? [{ value: now.timeZone, label: now.timeZone }, ...ZONES] : ZONES;
  const inRow = (index: number, key: 'calc' | 'kind') => String(form.getValues(`salaryTemplate.${index}.${key}`));

  return (
    <Form form={form} label="HR settings">
      <Card title="Employee codes">
        <Stack spacing={1.5}>
          <Row>
            <FormText name="codePrefix" label="Code prefix" slotProps={{ htmlInput: { maxLength: S.prefixMax, style: { textTransform: 'uppercase' } } }} />
            <FormNumber name="codeDigits" label="Digits in the code" />
          </Row>
          <FormNumber name="nextCode" label="Next code number"
            hint={`The next hire gets ${(now.codePrefix || 'EMP').toUpperCase()}-${(now.nextCode || '1').padStart(Number(now.codeDigits) || 4, '0')}.`} />
        </Stack>
      </Card>

      <Card title="New hires">
        <Stack spacing={1.5}>
          <Row>
            <FormNumber name="defaultNoticeDays" label="Notice period (days)" />
            <FormNumber name="probationMonths" label="Probation (months)" />
          </Row>
          <Typography variant="body2" color="text.secondary">
            Departments, locations, teams, grades and shifts are in <Link component={RouterLink} to={sectionPath(org, 'company')}>Company setup</Link>.
          </Typography>
        </Stack>
      </Card>

      <Card title="Work week and leave">
        <Stack spacing={1.5}>
          <FormCheckboxes name="weeklyOffDays" label="Weekly days off" options={WEEKDAYS.map(([value, label]) => ({ value, label }))} />
          <Row>
            <FormNumber name="hoursPerDay" label="Working hours a day" hint="What the Time Tracker expects of someone without hours of their own." slotProps={{ htmlInput: { step: 0.25, min: 0 } }} />
            <FormSelect name="country" label="Country" none="Not set" options={countries.offered(now.country)} hint="Its holidays and leave count for everyone without a country of their own." />
          </Row>
          <Row>
            <FormSelect name="leaveYearStartMonth" label="Leave year starts in" options={MONTHS.map((label, i) => ({ value: String(i + 1), label }))} />
            <FormNumber name="backdateDays" label="Leave can be backdated by (days)" />
          </Row>
          <FormNumber name="trackingStartYear" label="Balances tracked from leave year" hint="Leave before this year does not count against balances. Leave empty to count everything." />
          <FormCheckbox name="managerDecides" label="A manager’s answer decides leave" hint="Otherwise HR sees what the manager answered and decides. Leave the balance does not cover always waits for HR." />
        </Stack>
      </Card>

      <Card title="Time zone">
        <FormAutocomplete name="timeZone" label="Time zone" options={zones} hint="Decides which day it is for joiners, leavers, leave and pay. It follows the app settings of Admin when they change; empty is UTC." />
      </Card>

      <Card title="Target reminders">
        <Stack spacing={1.5}>
          <FormCheckbox name="targetReminders" label="Remind people to report on their targets" hint="Once a day on the Employee portal and by email, until the report is in. A target without a due day is due when its month ends." />
          <Row>
            <FormNumber name="targetRemindBefore" label="Start (days before the due day)" disabled={!now.targetReminders} />
            <FormNumber name="targetRemindAfter" label="Stop (days after the due day)" disabled={!now.targetReminders} />
          </Row>
        </Stack>
      </Card>

      <Card title="Policies everyone accepts">
        <FormCheckboxes name="staffPolicies" label="Policy categories" options={policies.options}
          hint="Legal’s policies of these categories wait for everyone on the Employee portal when they must be accepted. Others wait only for the people you ask." />
      </Card>

      <Card title="Pay calendar">
        <Stack spacing={1.5}>
          <Row>
            <FormSelect name="payTiming" label="Salary is paid" options={picks(PAY_TIMING)} />
            <FormNumber name="payDay" label="Pay day" hint="Day of the month; a short month pays on its last day." />
          </Row>
          <Row>
            <FormNumber name="draftLeadDays" label="Draft the run (days before)" />
            <FormNumber name="runFromDay" label="Payroll of a month opens on day" hint="Before this day of the month nobody can prepare its payroll. Empty: any day." />
          </Row>
          <FormCheckbox name="autoDraft" label="Prepare the run automatically" hint="On that day a draft is made for you. HR still checks and approves it; a draft you delete is not made again." />
          <FormCheckbox name="emailPayslips" label="Email payslips when a run is released" hint="Everyone gets theirs as a PDF at their work email. You can also send them from the run." />
          <Typography variant="body2" color="text.secondary">
            Pay types, deductions and income tax are in <Link component={RouterLink} to={sectionPath(org, 'pay-rules')}>Payroll rules</Link>.
          </Typography>
        </Stack>
      </Card>

      <Card title="On every payslip">
        <Stack spacing={1.5}>
          <Typography variant="body2" color="text.secondary">The organization’s logo and name stand on top, then these. The person’s tax ID and social security number are printed when their record has them. A logo prints when it is a PNG or a JPEG.</Typography>
          <FormText name="payslipAddress" label="Company address" multiline minRows={3} />
          <FormText name="payslipContact" label="HR contact" hint="Who to ask about a payslip: an email, a phone number or both." />
        </Stack>
      </Card>

      <Card title="Salary template">
        <Stack spacing={1.5}>
          <Typography variant="body2" color="text.secondary">The pay lines offered when a salary is set. The first line is the basic. Percentages and the balance are worked out from the annual CTC; fixed amounts are optional.</Typography>
          <FormRows name="salaryTemplate" label="Template lines" rowTitle={(_, i) => `Line ${i + 1}`} addLabel="Add template line" newRow={() => LINE} max={S.templateMax} reorderable>
            {(nameOf, i) => (
              <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr', lg: '2fr 1.4fr 1.4fr 1fr auto' }, gap: 1.5, alignItems: 'start' }}>
                <FormText name={nameOf('label')} label="Name" required />
                <FormSelect name={nameOf('kind')} label="Kind" options={picks(LINE_KIND)} onChange={(kind) => kind !== 'earning' && form.setValue(`salaryTemplate.${i}.targetLinked`, false)} />
                <FormSelect name={nameOf('calc')} label="Worked out as" options={picks(CALC)} onChange={(calc) => calc === 'balance' && form.setValue(`salaryTemplate.${i}.amount`, '')} />
                <FormNumber name={nameOf('amount')} label={inRow(i, 'calc').startsWith('percent') ? 'Percent' : 'Amount'} disabled={inRow(i, 'calc') === 'balance'} />
                <FormCheckbox name={nameOf('targetLinked')} label="Linked to targets" disabled={inRow(i, 'kind') !== 'earning'} />
              </Box>
            )}
          </FormRows>
        </Stack>
      </Card>
      <FormSubmit>Save settings</FormSubmit>
    </Form>
  );
}
