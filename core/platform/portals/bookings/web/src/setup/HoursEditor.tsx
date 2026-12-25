/** When somebody or something can be booked: the usual week, and the days that are different. */
import {
  Card, Form, FormCheckboxes, FormDate, FormRows, FormSubmit, FormSwitch, FormText, FormTime, msg, notifySuccess, rules, useApi, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Hours, HoursPage, Span } from '../api.ts';
import { dayText, Loaded, send, Side, useDesk } from '../common.tsx';

/** Monday first, as people read a week; the number is the server's, which starts on Sunday. */
const WEEK = [['1', 'Monday'], ['2', 'Tuesday'], ['3', 'Wednesday'], ['4', 'Thursday'], ['5', 'Friday'], ['6', 'Saturday'], ['0', 'Sunday']].map(([value, label]) => ({ value: value!, label: label! }));
const dayNames = (days: readonly string[]): string => WEEK.filter((d) => days.includes(d.value)).map((d) => d.label).join(', ');

type Open = Span & { days: string[] };
type Special = Span & { date: string; note: string };

/** Days with the same hours share a row. */
export function weekRows(week: readonly Span[][]): Open[] {
  const rows = new Map<string, Open>();
  for (const { value } of WEEK) {
    for (const s of week[Number(value)]!) {
      const key = `${s.from}-${s.until}`;
      rows.set(key, { ...shown(s), days: [...(rows.get(key)?.days ?? []), value] });
    }
  }
  return [...rows.values()];
}

/** A clock has no 24:00, so the end of the day is 00:00 in the form. */
export const shown = ({ from, until }: Span): Span => ({ from, until: until === '24:00' ? '00:00' : until });
export const kept = ({ from, until }: Span): Span => ({ from, until: until === '00:00' ? '24:00' : until });

export function hoursOf(week: readonly Open[], days: readonly Special[]): Hours {
  const out = new Map<string, { date: string; spans: Span[]; note: string }>();
  for (const { date, note, ...span } of days) {
    const day = out.get(date) ?? { date, spans: [], note: '' };
    out.set(date, { date, spans: span.from ? [...day.spans, kept(span)] : day.spans, note: note || day.note });
  }
  return { week: [0, 1, 2, 3, 4, 5, 6].map((n) => week.filter((w) => w.days.includes(String(n))).map(kept)), days: [...out.values()] };
}

const isAfter = msg('The end must be after the start.');
const ends = (until: string | undefined, from: string) => !until || !from || until === '00:00' || until > from;
export const spanFields = {
  from: y.string().required('Enter when it opens.'),
  until: y.string().required('Enter when it closes.').test('after', isAfter, (until, { parent }) => ends(until, (parent as Span).from)),
};
export const hoursSchema = y.object({
  own: y.boolean().required(),
  week: y.array(y.object({
    days: y.array(y.string().required()).min(1, msg('Choose at least one day.')).required(),
    ...spanFields,
  })).required(),
  days: y.array(y.object({
    date: rules.day().required('Choose the day.'),
    from: y.string().default('').test('both', msg('Enter both times, or none when it is closed.'), (from, { parent }) => Boolean(from) === Boolean((parent as Span).until)),
    until: y.string().default('').test('after', isAfter, (until, { parent }) => ends(until, (parent as Span).from)),
    note: rules.text(200),
  })).required(),
});

function Editor({ owner, page, inherits, onSaved }: Readonly<{ owner: string; page: HoursPage; inherits: string; onSaved: () => void }>) {
  const { api } = useDesk();
  const days: Special[] = page.hours.days.flatMap((d) => (d.spans.length > 0 ? d.spans.map(shown) : [{ from: '', until: '' }]).map((s) => ({ date: d.date, note: d.note, ...s })));
  const form = useSchemaForm(hoursSchema, {
    defaultValues: { own: page.own || !inherits, week: weekRows(page.hours.week), days },
    onSubmit: async (v) => {
      await send('PUT', api(`hours/${owner}`), { hours: v.own ? hoursOf(v.week, v.days) : null });
      notifySuccess('The hours are saved.');
      onSaved();
    },
  });
  const own = form.watch('own');
  return (
    <Form form={form} label="Opening hours">
      {inherits && <FormSwitch name="own" label="Has its own hours" hint={own ? undefined : `${inherits} count now.`} />}
      {own && (
        <>
          <Card title="Every week">
            <FormRows
              name="week" label="Hours" addLabel="Add hours" max={40} newRow={() => ({ days: ['1', '2', '3', '4', '5'], from: '09:00', until: '17:00' })} rowTitle={(row: Open) => dayNames(row.days) || 'No day'}
            >
              {(nameOf) => (
                <Stack spacing={1.5}>
                  <FormCheckboxes name={nameOf('days')} label="Days" options={WEEK} />
                  <Side><FormTime name={nameOf('from')} label="From" required /><FormTime name={nameOf('until')} label="Until" required hint="00:00 is midnight." /></Side>
                </Stack>
              )}
            </FormRows>
          </Card>
          <Card title="Days that are different">
            <FormRows
              name="days" label="Day" addLabel="Add a day" max={400} newRow={() => ({ date: '', from: '', until: '', note: '' })} rowTitle={(row: Special) => (row.date ? dayText(row.date) : 'New day')}
            >
              {(nameOf) => (
                <Side>
                  <FormDate name={nameOf('date')} label="Day" required /><FormText name={nameOf('note')} label="Why" />
                  <FormTime name={nameOf('from')} label="From" hint="Leave both empty when it is closed." /><FormTime name={nameOf('until')} label="Until" />
                </Side>
              )}
            </FormRows>
          </Card>
        </>
      )}
      <Typography variant="body2" color="text.secondary">Times as the clock shows them in {page.timeZone}, in summer and in winter.</Typography>
      <div><FormSubmit>Save hours</FormSubmit></div>
    </Form>
  );
}

/** `inherits` says whose hours count while it has none of its own; empty for the hours everybody starts with. */
export function HoursEditor({ owner, inherits }: Readonly<{ owner: string; inherits: string }>) {
  const { api } = useDesk();
  const state = useApi<HoursPage>(api(`hours/${owner}`));
  return <Loaded state={state}>{(page) => <Editor key={JSON.stringify(page)} owner={owner} page={page} inherits={inherits} onSaved={state.reload} />}</Loaded>;
}
