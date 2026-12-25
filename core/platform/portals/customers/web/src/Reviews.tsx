/** Reviews: the ones to answer, what guests say by month, place and theme, every review, and the rules. */
import {
  act, dayOf, errorMessage, Form, FormDate, FormDialog, FormNumber, FormSelect, FormStaff, FormSubmit, FormText, Line, Lines, Loaded, moment, notifyError, notifySuccess, Page, refTitle, rules, send, Side, UrlTabs, useApi, useChoices, useDesk,
  useOptions, useSchemaForm, y, type PortalRecord,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Imported, ReviewRules } from './api.ts';
import { Choice, Everything, useInStatus } from './common.tsx';
import { RATINGS, words } from './CustomerActions.tsx';
import { ReviewFigures } from './ReviewFigures.tsx';

type Done = Readonly<{ onDone: () => void; onClose: () => void }>;

export const replySchema = y.object({ text: words(4000).required('Write the answer.') });
export const writtenSchema = y.object({
  place: y.string().required('Choose the place.'), author: words(100).default(''), stars: rules.whole(1, 5, 'Choose 1 to 5.').required('Choose 1 to 5.'), text: words(4000).default(''), day: rules.day().required('Choose the day.'),
});
export const importSchema = y.object({ place: y.string().required('Choose the place.'), csv: y.string().trim().required('Choose a file or paste the rows.') });
const whole = (least: number, most: number) => rules.whole(least, most, `Use ${least} to ${most}.`).required(`Use ${least} to ${most}.`);
export const reviewRulesSchema = y.object({ lowStars: whole(0, 4), dueDays: whole(1, 60), owner: y.string().default(''), tone: words(300).default('') });

function Reply({ review, onDone, onClose }: Done & { review: PortalRecord }) {
  const { api } = useDesk('reviews');
  const [busy, setBusy] = useState(false);
  const [by, setBy] = useState(review.values.draftBy);
  const at = (what: string) => api(`reviews/one/${review.id}/${what}`);
  const google = review.values.origin === 'google';
  const end = () => { onDone(); onClose(); };
  const form = useSchemaForm(replySchema, {
    defaultValues: { text: String(review.values.draft ?? '') },
    onSubmit: async (v) => {
      // A refusal of Google is kept at the review, so the list behind this is read again either way.
      if (await act(() => send('POST', at('reply'), v), google ? 'Answered on Google.' : 'Answer saved.')) end();
      else onDone();
    },
  });
  const suggest = async () => {
    setBusy(true);
    try {
      const { values } = await send<PortalRecord>('POST', at('suggest'));
      form.setValue('text', String(values.draft), { shouldDirty: true, shouldValidate: true });
      setBy(values.draftBy);
      onDone();
    } catch (error) { notifyError(errorMessage(error)); }
    setBusy(false);
  };
  const keep = async () => { if (await act(() => send('POST', at('draft'), form.getValues()), 'Draft kept.')) end(); };
  return (
    <FormDialog
      title={`Answer ${String(review.values.author)}`} description={String(review.values.text || 'No words, only stars.')} submitLabel={google ? 'Approve and send' : 'Save the answer'} busyLabel="Sending…" form={form} disabled={busy} onClose={onClose}
    >
      {by === 'ai' && <Alert severity="info">AI wrote this draft. Read it before you send it.</Alert>}
      <FormText name="text" label="Answer" required multiline minRows={4} hint={google ? 'Everybody sees it on Google.' : 'This review is not from Google: the answer is only written down here.'} />
      <Stack direction="row" spacing={1}>
        <Button size="small" variant="outlined" disabled={busy || form.busy} onClick={() => void suggest()}>{busy ? 'Writing…' : 'Let AI write a draft'}</Button>
        <Button size="small" color="inherit" disabled={busy || form.busy} onClick={() => void keep()}>Keep as a draft</Button>
      </Stack>
    </FormDialog>
  );
}

function Written({ onDone, onClose }: Done) {
  const { api } = useDesk('reviews');
  const places = useOptions('places');
  const today = dayOf(new Date());
  const form = useSchemaForm(writtenSchema, {
    defaultValues: { place: '', author: '', stars: '5', text: '', day: today },
    onSubmit: async (v) => { if (await act(() => send('POST', api('reviews/written'), v), 'Review saved.')) { onDone(); onClose(); } },
  });
  return (
    <FormDialog title="Write down a review" description="One from another site or from paper." form={form} onClose={onClose}>
      <FormSelect name="place" label="Place" required options={places} />
      <Side><FormText name="author" label="Written by" /><FormDate name="day" label="Written on" required /></Side>
      <FormSelect name="stars" label="Stars" required options={RATINGS} />
      <FormText name="text" label="Review" multiline minRows={3} />
    </FormDialog>
  );
}

function Import({ onDone, onClose }: Done) {
  const { api } = useDesk('reviews');
  const places = useOptions('places');
  const [problems, setProblems] = useState<Imported['problems']>([]);
  const form = useSchemaForm(importSchema, {
    defaultValues: { place: '', csv: '' },
    onSubmit: async (v) => {
      const { added, known, problems: wrong } = await send<Imported>('POST', api('reviews/import'), v);
      notifySuccess(`${added} new, ${known} known already.`);
      onDone();
      if (wrong.length) setProblems(wrong);
      else onClose();
    },
  });
  const read = async (files: FileList) => form.setValue('csv', await files[0]!.text(), { shouldDirty: true, shouldValidate: true });
  return (
    <FormDialog title="Bring in reviews" description="A CSV file with the columns name, stars, review and date (YYYY-MM-DD). Up to 500 rows; the ones that are here already are left out." submitLabel="Bring in" form={form} onClose={onClose}>
      <FormSelect name="place" label="Place" required options={places} />
      <Button component="label" variant="outlined" sx={{ alignSelf: 'flex-start' }}>
        Choose a file
        <input hidden type="file" accept=".csv,text/csv" aria-label="CSV file" onChange={(e) => void read(e.target.files!)} />
      </Button>
      <FormText name="csv" label="Rows" required multiline minRows={4} maxRows={10} />
      {problems.length > 0 && <Alert severity="warning">{problems.map((p) => <div key={p.row}>{`Row ${p.row}: ${p.why}`}</div>)}</Alert>}
    </FormDialog>
  );
}

function ToAnswer() {
  const { api } = useDesk('reviews');
  const lists = [useInStatus('reviews', 'failed', 'at', 'desc'), useInStatus('reviews', 'draft', 'at', 'desc'), useInStatus('reviews', 'new', 'at', 'desc')];
  const [open, setOpen] = useState<PortalRecord | 'written' | 'import' | null>(null);
  const reload = () => lists.forEach((l) => l.reload());
  const dialog = { onDone: reload, onClose: () => setOpen(null) };
  const close = async (id: string) => { if (await act(() => send('POST', api(`reviews/one/${id}/close`)), 'Closed.')) reload(); };
  return (
    <>
      <Lines
        title="Waiting for an answer" empty="Every review has an answer."
        action={<><Button color="inherit" onClick={() => setOpen('import')}>Bring in a file</Button><Button variant="contained" onClick={() => setOpen('written')}>Write one down</Button></>}
      >
        {lists.flatMap((l) => l.items).map((r) => (
          <Line
            key={r.id} main={`${String(r.values.rating)} of 5, ${String(r.values.author)}`}
            detail={<>{[refTitle(r, 'place'), moment(String(r.values.at)), r.values.text].filter(Boolean).join(' · ')}{Boolean(r.values.problem) && <Typography variant="body2" color="error">{String(r.values.problem)}</Typography>}</>}
            end={<>
              <Choice module="reviews" value={r.values.status} />
              <Button size="small" variant="contained" aria-label={`Answer ${String(r.values.author)}`} onClick={() => setOpen(r)}>Answer</Button>
              <Button size="small" aria-label={`Close ${String(r.values.author)} without an answer`} onClick={() => void close(r.id)}>Needs no answer</Button>
            </>}
          />
        ))}
      </Lines>
      {open === 'written' && <Written {...dialog} />}
      {open === 'import' && <Import {...dialog} />}
      {open !== null && typeof open === 'object' && <Reply review={open} {...dialog} />}
    </>
  );
}

function RulesForm({ now, reload }: Readonly<{ now: ReviewRules; reload: () => void }>) {
  const { api, boss } = useDesk('reviews');
  const form = useSchemaForm(reviewRulesSchema, {
    defaultValues: { lowStars: String(now.lowStars), dueDays: String(now.dueDays), owner: now.owner, tone: now.tone },
    onSubmit: async (v) => { if (await act(() => send('PUT', api('reviews/rules'), v), 'Saved.')) reload(); },
  });
  return (
    <Form form={form} label="Rules">
      <Side>
        <FormNumber name="lowStars" label="A complaint from this many stars down" hint="0 makes no complaints of reviews." />
        <FormNumber name="dueDays" label="Days to solve a complaint" />
      </Side>
      <FormStaff name="owner" label="Takes care of complaints" hint="Where the place names nobody." />
      <FormText name="tone" label="How answers should sound" hint="For the AI's drafts, such as: warm and short, signed by the team." />
      <FormSubmit disabled={!boss} />
      {!boss && <Typography variant="body2" color="text.secondary">Only owners and admins change these.</Typography>}
    </Form>
  );
}

function Rules() {
  const state = useApi<ReviewRules>(useDesk('reviews').api('reviews/rules'));
  return <Loaded state={state}>{(now) => <RulesForm key={now.savedAt} now={now} reload={state.reload} />}</Loaded>;
}

export function Reviews({ title }: Readonly<{ title: string }>) {
  const { label } = useChoices('reviews', 'themes');
  return (
    <Page title={title}>
      <UrlTabs
        label="Reviews"
        items={[
          { value: 'waiting', label: 'To answer', content: <ToAnswer /> }, { value: 'figures', label: 'What guests say', content: <ReviewFigures theme={label} /> },
          { value: 'all', label: 'All reviews', content: <Everything module="reviews" title="All reviews" /> }, { value: 'rules', label: 'Rules', content: <Rules /> },
        ]}
      />
    </Page>
  );
}
