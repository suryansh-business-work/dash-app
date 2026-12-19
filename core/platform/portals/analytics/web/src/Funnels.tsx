import {
  Card, Form, FormNumber, FormSelect, FormSubmit, FormText, moduleApi, type RecordPage, request, ScrollBox, SectionHeader, useApi, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Autocomplete from '@mui/material/Autocomplete';
import Box from '@mui/material/Box';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { analyticsApi, type FunnelAnswer, type FunnelSteps, type StepChoice } from './api.ts';
import { formatDuration, formatFigure } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { CountList, halves, Records, Truncated } from './Shared.tsx';

/** In the list, a funnel made of the organization's goals rather than a saved one. */
const READY = 'ready:';
const KINDS = ['event', 'screen', 'element'];

/** One step per line, `event:`, `screen:` or `element:` and a value; a bare line is an event name. */
export function stepsOf(text: string): Array<{ kind: string; value: string }> {
  return text
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean)
    .map((l) => {
      const at = l.indexOf(':');
      const kind = at > 0 ? l.slice(0, at).trim() : '';
      return KINDS.includes(kind) ? { kind, value: l.slice(at + 1).trim() } : { kind: 'event', value: l };
    });
}

const DAYS = 'Allow 1 to 30 days to finish';
const schema = y.object({
  steps: y.string().defined()
    .test('count', 'A funnel has 2 to 8 steps, one per line', (text) => stepsOf(text).length >= 2 && stepsOf(text).length <= 8)
    .test('values', 'Every step needs a value', (text) => stepsOf(text).every((s) => s.value !== '')),
  windowDays: y.number().required('Enter a number of days').min(1, DAYS).max(30, DAYS),
});

const stepLabel = (s: { kind: string; value: string }) => (s.kind === 'event' ? s.value : `${s.kind === 'screen' ? 'Screen' : 'Click'}: ${s.value}`);

const GROUPS = [
  ['events', 'Events'],
  ['screens', 'Screens'],
  ['elements', 'Clicks'],
] as const;

/** Adds a step from what the apps really sent in the last 30 days, the most common first. */
function StepPicker({ known, onAdd }: Readonly<{ known: FunnelSteps | null; onAdd: (step: string) => void }>) {
  const options = GROUPS.flatMap(([key, group]) => (known?.[key] ?? []).map((o) => ({ ...o, group })));
  const [text, setText] = useState('');
  return (
    <Autocomplete<StepChoice & { group: string }>
      size="small"
      options={options}
      groupBy={(o) => o.group}
      getOptionLabel={(o) => o.label}
      getOptionKey={(o) => o.step}
      value={null}
      inputValue={text}
      onInputChange={(_, next, why) => setText(why === 'input' ? next : '')}
      // The box never holds a value, so the only change is a choice.
      onChange={(_, o) => onAdd(o!.step)}
      noOptionsText="Nothing sent by that name in the last 30 days"
      renderOption={({ key, ...props }, o) => <li key={key} {...props}>{`${o.label} · ${o.count.toLocaleString()}`}</li>}
      renderInput={(params) => <TextField {...params} label="Add a step" helperText="From what your apps sent in the last 30 days" />}
      sx={{ maxWidth: 480 }}
    />
  );
}

/** Funnels: how many people get from a first step to a last one, within a window, and where the rest stop. */
export function Funnels({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const saved = useApi<RecordPage>(`${moduleApi(org.slug, 'funnels')}?pageSize=100`);
  const known = useApi<FunnelSteps>(analyticsApi(org.slug, 'funnel-steps'));
  const [answer, setAnswer] = useState<FunnelAnswer | null>(null);
  const form = useSchemaForm(schema, {
    defaultValues: { funnel: '', steps: '', windowDays: '7' },
    onSubmit: async (body) => setAnswer(await request<FunnelAnswer>(`${analyticsApi(org.slug, 'funnel')}?${query}`, { method: 'POST', body })),
  });

  const pick = (id: string) => {
    if (id.startsWith(READY)) {
      form.setValue('steps', known.data!.ready[Number(id.slice(READY.length))]!.steps.join('\n'));
      return;
    }
    const f = saved.data?.items.find((r) => r.id === id);
    form.reset({ funnel: id, steps: String(f?.values.steps ?? ''), windowDays: String(f?.values.windowDays ?? 7) });
    setPeriod({ ...period, platform: String(f?.values.platform ?? 'all') });
  };
  const add = (step: string) => {
    form.setValue('funnel', '');
    form.setValue('steps', [form.getValues('steps').trimEnd(), step].filter(Boolean).join('\n'));
  };

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Pick a saved funnel or write the steps, then run it over a period." actions={<PeriodBar value={period} onChange={setPeriod} platforms />} />
      <Card title="Run a funnel">
        <Form form={form} spacing={1.5}>
          <FormSelect name="funnel" label="Saved funnel" onChange={pick}>
            <MenuItem value="">Write the steps here</MenuItem>
            {(saved.data?.items ?? []).map((r) => <MenuItem key={r.id} value={r.id}>{String(r.values.name ?? r.id)}</MenuItem>)}
            {(known.data?.ready ?? []).map((r, i) => <MenuItem key={r.name} value={`${READY}${i}`}>{`Ready-made: ${r.name}`}</MenuItem>)}
          </FormSelect>
          <StepPicker known={known.data} onAdd={add} />
          <FormText name="steps" label="Steps" hint="One per line: event:sign_up, screen:Checkout or element:Checkout|pay-button" multiline minRows={3} />
          <FormNumber name="windowDays" label="Days to finish" sx={{ maxWidth: 200 }} />
          <FormSubmit busyLabel="Running…" sx={{ alignSelf: 'flex-start' }}>Run</FormSubmit>
        </Form>
      </Card>
      {answer && (
        <Stack spacing={2}>
          <Truncated truncated={answer.truncated} />
          <PageChart
            title="People at each step"
            type="bar"
            axis="category"
            labels={answer.steps.map(stepLabel)}
            series={[{ key: 'entered', label: 'People', data: answer.result.map((r) => r.entered) }]}
          />
          <Card title="Steps">
            <ScrollBox label="Steps">
              <Table size="small" aria-label="Steps">
                <TableHead>
                  <TableRow>
                    <TableCell>Step</TableCell><TableCell align="right">People</TableCell><TableCell align="right">From the step before</TableCell>
                    <TableCell align="right">From the start</TableCell><TableCell align="right">Stopped here</TableCell><TableCell align="right">Median time</TableCell>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {answer.result.map((r, i) => (
                    <TableRow key={`${i}-${answer.steps[i]?.value}`}>
                      <TableCell>{i + 1}. {answer.steps[i] ? stepLabel(answer.steps[i]) : ''}</TableCell>
                      <TableCell align="right">{r.entered.toLocaleString()}</TableCell>
                      <TableCell align="right">{formatFigure(r.conversionFromPrevious, 'percent')}</TableCell>
                      <TableCell align="right">{formatFigure(r.conversionFromStart, 'percent')}</TableCell>
                      <TableCell align="right">{r.dropped.toLocaleString()}</TableCell>
                      <TableCell align="right">{formatDuration(r.medianMsFromPrevious)}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </ScrollBox>
          </Card>
          <Box sx={halves}>
            {answer.steps.map((s, i) => (answer.afterStopping[i]?.length ? (
              <CountList key={`${i}-${s.value}`} title={`Stopped at ${i + 1}. ${stepLabel(s)}: where they went`} counts={answer.afterStopping[i]} label={(k) => k || 'Nowhere: they left'} />
            ) : null))}
          </Box>
        </Stack>
      )}
      <Records id="funnels" title="Saved funnels" />
    </Stack>
  );
}
