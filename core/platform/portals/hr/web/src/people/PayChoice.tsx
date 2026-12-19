/** What the payroll rules make of one person: their own tax and deduction choices, and this month's salary as it would be now. */
import { Card, dates, FormAutocomplete, FormDialog, formatMoney, FormNumber, FormSelect, FormSwitch, FormText, KeyValues, notifySuccess, useApi, useSchemaForm, type FormOption } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { hrApi, hrPut } from '../api.ts';
import { asChoices, Loaded } from '../common.tsx';
import { choiceSchema, MODE, typed } from '../payrules/rules.ts';

type Choice = { version: number; taxExempt: boolean; taxPercent: number | null; regime: string; skip: string[]; note: string };
export type PersonRules = {
  choice: Choice; tables: string[]; deductions: FormOption[]; mode: string; month: string;
  estimate: { gross: number; taxable: number; tax: number; deductions: number; net: number } | null;
};

function ChoiceDialog({ path, org, data, onClose, onDone }: Readonly<{ path: string; org: string; data: PersonRules; onClose: () => void; onDone: () => void }>) {
  const { choice, tables, deductions } = data;
  const form = useSchemaForm(choiceSchema, {
    defaultValues: { taxExempt: choice.taxExempt, taxPercent: typed(choice.taxPercent), regime: choice.regime, skip: choice.skip, note: choice.note },
    onSubmit: async (values) => {
      await hrPut(org, path, { version: choice.version, ...values });
      notifySuccess('Saved. Drafts of payroll follow when they are worked out again.');
      onDone();
    },
  });
  return (
    <FormDialog title="Tax and deductions" form={form} onClose={onClose}>
      <FormSwitch name="taxExempt" label="Pays no income tax" />
      {!form.watch('taxExempt') && (
        <>
          <FormSelect name="regime" label="Tax table" none="The usual one" options={asChoices(tables)} />
          <FormNumber name="taxPercent" label="Own tax percentage" hint="Instead of the rule for everyone. Empty: the rule." slotProps={{ htmlInput: { step: 'any', min: 0, max: 100 } }} />
        </>
      )}
      <FormAutocomplete name="skip" label="Deductions that do not apply" multiple options={deductions} />
      <FormText name="note" label="Note" multiline minRows={2} />
    </FormDialog>
  );
}

export function PayChoice({ org, id }: Readonly<{ org: string; id: string }>) {
  const path = `employees/${encodeURIComponent(id)}/pay-rules`;
  const state = useApi<PersonRules>(hrApi(org, path));
  const [editing, setEditing] = useState(false);
  return (
    <Card title="Tax and deductions">
      <Loaded state={state}>
        {(data) => {
          const { choice: c, estimate: e } = data;
          const own = c.taxPercent === null ? c.regime || MODE[data.mode] : `${c.taxPercent}% of the taxable pay`;
          return (
            <Stack spacing={1.5}>
              <KeyValues items={[
                ['Income tax', c.taxExempt ? 'None: exempt' : own], ['Left out', data.deductions.filter((d) => c.skip.includes(d.value)).map((d) => d.label).join(', ')], ['Note', c.note],
              ]} />
              {e && (
                <>
                  <Typography variant="body2" color="text.secondary">{dates.formatMonth(data.month)}, worked out as of now:</Typography>
                  <KeyValues columns={4} items={[['Gross pay', formatMoney(e.gross)], ['Income tax', formatMoney(e.tax)], ['All deductions', formatMoney(e.deductions)], ['Net pay', formatMoney(e.net)]]} />
                </>
              )}
              <Box><Button variant="outlined" color="inherit" onClick={() => setEditing(true)}>Change tax and deductions</Button></Box>
              {editing && <ChoiceDialog path={path} org={org} data={data} onClose={() => setEditing(false)} onDone={() => { setEditing(false); state.reload(); }} />}
            </Stack>
          );
        }}
      </Loaded>
    </Card>
  );
}
