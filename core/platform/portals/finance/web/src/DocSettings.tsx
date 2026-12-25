/**
 * Invoice settings: whose name the documents carry, how invoices are numbered, the tax rates and terms they offer,
 * when late ones are reminded, and the words of every document, with a live sample beside them.
 */
import { ApiError, Card, errorMessage, Form, FormNumber, FormRows, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, rules, SectionHeader, useApi, useDebounced, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useEffect, useState, type ReactNode } from 'react';
import { docSettingsPath, previewDocument, saveDocSettings, type DocSettings as Settings, type DocSettingsAnswer, type PaperData, type Template } from './billing.ts';
import { Loading, Problem, ReadOnlyNote, useManager } from './common.tsx';
import { Field } from './Field.tsx';
import { PaperView } from './Paper.tsx';
import { pct, words } from './schemas.ts';

type RateDraft = { id: string; name: string; pct: string; parts: string };
type Draft = Omit<Settings, 'taxRates' | 'reminderDays' | 'yearStartMonth' | 'numberDigits' | 'paymentTermsDays'> & { taxRates: RateDraft[]; reminderDays: string; yearStartMonth: string; numberDigits: string; paymentTermsDays: string };

const MONTHS = [{ value: '0', label: 'Never' }, ...['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'].map((m, i) => ({ value: String(i + 1), label: `Every ${m}` }))];
const EMPTY: Template = { heading: '', terms: '', footer: '', note: '' };
const list = (s: string) => s.split(',').map((x) => x.trim()).filter(Boolean);

/** The settings as the form holds them, with words for each of `kinds`. */
export const draftOf = (s: Settings, kinds: readonly string[]): Draft => ({
  ...s,
  yearStartMonth: String(s.yearStartMonth), numberDigits: String(s.numberDigits), paymentTermsDays: String(s.paymentTermsDays),
  templates: Object.fromEntries(kinds.map((kind) => [kind, s.templates[kind] ?? EMPTY])),
  taxRates: s.taxRates.map((r) => ({ id: r.id, name: r.name, pct: String(r.pct), parts: r.parts.map((p) => `${p.name} ${p.pct}`).join(', ') })),
  reminderDays: s.reminderDays.join(', '),
});

const PREFIX = 'Use 1 to 12 letters, digits or dashes (INV).';
const PARTS = 'Write each part with its percentage, like CGST 9, SGST 9.';
const onOff = () => y.boolean().required();
const template = y.object({ heading: rules.text(60), terms: rules.text(4000), footer: rules.text(300), note: rules.text(2000) });
/** Whether the parts add up to the rate, the server says: it knows how they are rounded. */
export const settingsSchema = y.object({
  businessName: rules.text(200), address: rules.text(600), supportEmail: rules.email(), supportPhone: rules.text(40), payInstructions: rules.text(2000),
  invoicePrefix: y.string().trim().required(PREFIX).matches(/^[A-Za-z0-9-]{1,12}$/, PREFIX),
  yearStartMonth: rules.whole(0, 12), numberDigits: rules.whole(3, 8, 'Choose 3 to 8 digits.'), paymentTermsDays: rules.whole(0, 365, 'Enter 0 to 365 days.'),
  taxInclusive: onOff(), roundTotal: onOff(), remindersOn: onOff(), notifyPayees: onOff(), payOnline: onOff(),
  reminderDays: rules.text(60).test('days', 'Write whole days with commas between, like -3, 1, 7.', (s) => list(s).every((d) => /^-?\d{1,3}$/.test(d)))
    .when('remindersOn', ([on], s) => (on ? s.required('Say on which days to remind.') : s)),
  taxRates: y.array(y.object({ id: rules.text(), name: words('Name the rate (up to 60 characters).', 60), pct: pct(100), parts: rules.text(300).test('parts', PARTS, (s) => list(s).every((p) => /^.+\s\d+(\.\d+)?$/.test(p))) })).max(30).required(),
  templates: y.lazy((all: Record<string, unknown>) => y.object(Object.fromEntries(Object.keys(all).map((kind) => [kind, template])))),
});

type Checked = Omit<Draft, 'taxRates' | 'yearStartMonth' | 'numberDigits' | 'paymentTermsDays'> & Pick<Settings, 'yearStartMonth' | 'numberDigits' | 'paymentTermsDays'> & { taxRates: Array<Omit<RateDraft, 'pct'> & { pct: number }> };
/** The checked draft as the server takes it: the two lists written as text are lists again. */
export const settingsOf = (d: Checked): Settings => ({
  ...d,
  reminderDays: list(d.reminderDays).map(Number),
  taxRates: d.taxRates.map(({ parts, ...r }) => ({ ...r, parts: list(parts).map((p) => ({ name: p.slice(0, p.lastIndexOf(' ')).trim(), pct: Number(p.slice(p.lastIndexOf(' ') + 1)) })) })),
});

export function DocSettings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const loaded = useApi<DocSettingsAnswer>(docSettingsPath(org.slug));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="How invoices, receipts and payment statements look, are numbered and remind." />
      {loaded.error ? <Problem error={loaded.error} retry={loaded.reload} /> : !loaded.data ? <Loading /> : <SettingsPage key={loaded.data.version} answer={loaded.data} reload={loaded.reload} />}
    </Stack>
  );
}

function SettingsPage({ answer, reload }: Readonly<{ answer: DocSettingsAnswer; reload: () => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const [stale, setStale] = useState(false);
  const [kind, setKind] = useState('invoice');
  const form = useSchemaForm(settingsSchema, {
    defaultValues: draftOf(answer.settings, answer.kinds.map((k) => k.id)),
    onSubmit: async (values) => {
      try {
        await saveDocSettings(org.slug, settingsOf(values as Checked), answer.version);
      } catch (error) {
        setStale(error instanceof ApiError && error.status === 409);
        throw error;
      }
      notifySuccess('Saved. New documents use these settings.');
      reload();
    },
  });
  const locked = { disabled: !manager };
  const part = (key: keyof Template) => ({ name: `templates.${kind}.${key}`, ...locked });
  const card = (name: string, children: ReactNode) => <Card title={name}><Stack spacing={2}>{children}</Stack></Card>;

  return (
    <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'minmax(0, 1fr) minmax(0, 1fr)' }, alignItems: 'start' }}>
      <Form form={form} label="Invoice settings">
        {!manager && <ReadOnlyNote />}
        {stale && <Alert severity="warning" action={<Button color="inherit" size="small" onClick={reload}>Load the newest</Button>}>Someone else saved these settings. Load them and make your change again.</Alert>}
        {card('Business', <>
          <FormText name="businessName" label="Business name" hint={`Empty: ${answer.business}.`} {...locked} />
          <FormText name="address" label="Address" multiline minRows={2} {...locked} />
          <FormText name="supportEmail" label="Email for questions" {...locked} />
          <FormText name="supportPhone" label="Phone for questions" {...locked} />
          <FormText name="payInstructions" label="How to pay" hint="Shown on every invoice: the account or link to pay to." multiline minRows={3} {...locked} />
          <FormSwitch name="payOnline" label="Ask the payment gateway for a page to pay each invoice on" {...locked} />
        </>)}
        {card('Numbers', <>
          <FormText name="invoicePrefix" label="Invoice prefix" hint={`The first number in a series looks like ${answer.nextNumber}.`} {...locked} />
          <FormSelect name="yearStartMonth" label="Start again from 1" options={MONTHS} {...locked} />
          <FormNumber name="numberDigits" label="Digits" {...locked} />
          <FormNumber name="paymentTermsDays" label="Days to pay" {...locked} />
        </>)}
        {card('Tax and rounding', <>
          <FormRows name="taxRates" label="Tax rates" newRow={() => ({ id: '', name: '', pct: '', parts: '' })} max={30} addLabel="Add tax rate" {...locked}>
            {(nameOf) => (
              <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
                <FormText name={nameOf('name')} label="Name" {...locked} />
                <FormNumber name={nameOf('pct')} label="Rate (%)" {...locked} />
                <FormText name={nameOf('parts')} label="Parts" hint="Like CGST 9, SGST 9. Empty for one tax." {...locked} />
              </Stack>
            )}
          </FormRows>
          <FormSwitch name="taxInclusive" label="New invoices have the tax inside the price" {...locked} />
          <FormSwitch name="roundTotal" label="Round totals to a whole amount" {...locked} />
        </>)}
        {card('Emails', <>
          <FormSwitch name="remindersOn" label="Remind customers of unpaid invoices" {...locked} />
          <FormText name="reminderDays" label="Remind on these days" hint="Days from the due date: -3 is 3 days before, 7 is a week late." {...locked} />
          <FormSwitch name="notifyPayees" label="Tell payees when a payment is approved, sent or failed" {...locked} />
        </>)}
        {card('Words', <>
          <Field label="Document" value={kind} onChange={setKind} options={answer.kinds.map((k) => ({ value: k.id, label: k.label }))} />
          <FormText key={`${kind}-heading`} {...part('heading')} label="Heading" hint={`Empty: ${answer.kinds.find((k) => k.id === kind)!.heading}.`} />
          <FormText key={`${kind}-terms`} {...part('terms')} label="Terms" multiline minRows={3} />
          <FormText key={`${kind}-footer`} {...part('footer')} label="Footer" />
          <FormText key={`${kind}-note`} {...part('note')} label="Message in its email" multiline minRows={2} />
        </>)}
        {manager && <FormSubmit sx={{ alignSelf: 'flex-start' }}>Save settings</FormSubmit>}
      </Form>
      <Sample org={org.slug} kind={kind} draft={JSON.stringify(form.watch())} />
    </Box>
  );
}

/** The document with the words being typed, made by the server like the real one. */
function Sample({ org, kind, draft }: Readonly<{ org: string; kind: string; draft: string }>) {
  const ready = useDebounced(draft, 500);
  const [paper, setPaper] = useState<PaperData | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    const typed: unknown = JSON.parse(ready);
    if (!settingsSchema.isValidSync(typed)) return undefined;
    let live = true;
    previewDocument(org, kind, settingsOf(settingsSchema.cast(typed, { stripUnknown: true }) as Checked)).then(
      (a) => { if (live) { setPaper(a.paper); setProblem(null); } },
      (e: unknown) => { if (live) setProblem(errorMessage(e)); },
    );
    return () => { live = false; };
  }, [org, kind, ready]);
  return (
    <Card title="Sample">
      {problem && <Alert severity="warning">{problem}</Alert>}
      {paper ? <PaperView paper={paper} /> : !problem && <Loading />}
    </Card>
  );
}
