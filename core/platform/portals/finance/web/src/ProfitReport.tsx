/** What the calculated offerings come to as charts, a PDF for anyone and an email to a colleague. */
import { Card, downloadBlob, errorMessage, formatMoney, FormDialog, FormStaff, FormText, notifyError, notifySuccess, orgCurrency, PartsChart, rules, TrendChart, usePortal, useSchemaForm, y, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { str, type ProfitEntry, type ProfitResult, type ProfitTotals } from './api.ts';
import { useManager } from './common.tsx';
import { mailScenario, profitPdf } from './desk.ts';

const MAIL = y.object({ to: y.string().required('Choose who gets it.'), note: rules.text(1000) });

/** Where the collected money ends up; what nobody keeps is tax and the channel's cut. */
export function partsOf(t: ProfitTotals): Array<{ label: string; value: number }> {
  const named = [
    { label: 'Business keeps', value: t.businessNet }, { label: 'Partners keep', value: t.partnerNet }, { label: 'Suppliers keep', value: t.supplierNet }, { label: 'Expenses', value: t.expenseTotal },
  ];
  const rest = Math.round((t.collectionTotal - named.reduce((sum, p) => sum + p.value, 0)) * 100) / 100;
  return [...named, { label: 'Tax and channel', value: rest }].filter((p) => p.value > 0);
}

export function ProfitReport({ name, entries, notes, answer, saved }: Readonly<{
  name: string; entries: ProfitEntry[]; notes: string; answer: { results: ProfitResult[]; totals: ProfitTotals }; saved: PortalRecord | null;
}>) {
  const { org } = usePortal();
  const manager = useManager();
  const [busy, setBusy] = useState(false);
  const [mailing, setMailing] = useState(false);
  const save = async () => {
    setBusy(true);
    try {
      downloadBlob(await profitPdf(org.slug, { name: name.trim(), entries, notes }), 'profit-report.pdf');
    } catch (error) {
      notifyError(errorMessage(error));
    }
    setBusy(false);
  };
  const of = (key: 'businessNet' | 'partnerNet' | 'supplierNet', label: string) => ({ key, label, data: answer.results.map((r) => r.scaled[key]) });
  return (
    <Card title="Report" action={(
      <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
        <Button size="small" color="inherit" loading={busy} onClick={() => void save()}>Download PDF</Button>
        {saved && manager && <Button size="small" color="inherit" onClick={() => setMailing(true)}>Email it</Button>}
      </Stack>
    )}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'repeat(2, minmax(0, 1fr))' } }}>
        <PartsChart title="Where the money goes" parts={partsOf(answer.totals)} format={formatMoney} />
        <TrendChart
          title="Who keeps what, by offering" type="bar" axis="category" labels={entries.map((e, i) => e.label || `Offering ${i + 1}`)} format="currency" currency={orgCurrency()}
          series={[of('businessNet', 'Business'), of('partnerNet', 'Partner'), of('supplierNet', 'Supplier')]}
        />
      </Box>
      {mailing && saved && <MailDialog scenario={saved} onClose={() => setMailing(false)} />}
    </Card>
  );
}

function MailDialog({ scenario, onClose }: Readonly<{ scenario: PortalRecord; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(MAIL, {
    defaultValues: { to: '', note: '' },
    onSubmit: async (values) => {
      await mailScenario(org.slug, scenario.id, values);
      notifySuccess('The report is on its way.');
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={`Email ${str(scenario.values.name)}`} description="It sends the scenario as it was saved last. It holds your margins, so it goes to people of your organization only." submitLabel="Send" onClose={onClose}>
      <FormStaff name="to" label="To" />
      <FormText name="note" label="Your words" multiline minRows={3} />
    </FormDialog>
  );
}
