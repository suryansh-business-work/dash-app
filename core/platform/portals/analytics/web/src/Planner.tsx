import {
  asError, Card, DataTable, errorMessage, Form, FormNumber, FormSubmit, notifyError, notifySuccess, orgCurrency, request, ScrollBox, SectionHeader, Stat, StatusChip, UrlTabs, useApi, useConfirm, useDebounced, usePortal,
  useSchemaForm, useWatch, y, type DataColumn,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { analyticsApi } from './api.ts';
import { formatUnit, when } from './format.ts';
import { PlanCharts } from './PlanCharts.tsx';
import { ModelDialog, PlanDialog, type Source } from './PlannerForms.tsx';
import { grid, Loaded } from './Shared.tsx';
import type { Calculated, ModelBody, ModelsAnswer, Plan, PlannerModel, PlanRow, PlansAnswer, Unit } from './teamApi.ts';

/** Opens a tab with a plan or a model. */
type Go = (to: { tab?: string; plan?: string; model?: string }) => void;

const UNIT: Record<Unit, string> = { number: '', money: ' (money)', percent: ' (%)' };
const isFigure = (typed: unknown) => String(typed).trim() !== '' && Number.isFinite(Number(typed));

/** The server's figures for what is typed, a moment after typing stops. It keeps the last ones meanwhile. */
function useCalculated(source: Source, typed: Record<string, unknown>) {
  const { org } = usePortal();
  const whole = Object.values(typed).every(isFigure);
  const values = Object.fromEntries(Object.entries(typed).map(([k, v]) => [k, Number(v)]));
  // While a field is empty, the last whole set of figures counts; a form starts with one.
  const last = useRef('');
  if (whole) last.current = JSON.stringify({ ...source, values });
  const body = useDebounced(last.current, 250);
  const [answer, setAnswer] = useState<{ data: Calculated | null; error: Error | null }>({ data: null, error: null });
  useEffect(() => {
    let current = true;
    // An answer to figures that were typed over since is of no use.
    const show = (next: Parameters<typeof setAnswer>[0]) => { if (current) setAnswer(next); };
    request<Calculated>(analyticsApi(org.slug, 'planner/calculate'), { method: 'POST', body: JSON.parse(body) }).then(
      (data) => show({ data, error: null }),
      (error: unknown) => show((was) => ({ ...was, error: asError(error) })),
    );
    return () => { current = false; };
  }, [body, org.slug]);
  return { ...answer, whole };
}

function Figures({ calculated: { results, charts }, currency }: Readonly<{ calculated: Calculated; currency: string }>) {
  return (
    <Stack spacing={2} sx={{ minWidth: 0 }}>
      <Box sx={grid}>
        {results.filter((r) => r.main).map((r) => <Stat key={r.key} label={r.label} value={formatUnit(r.value, r.unit, currency)} hint={r.value === null ? 'Cannot be calculated from these figures.' : r.note} />)}
      </Box>
      <PlanCharts charts={charts} currency={currency} />
      <Card title="How it is calculated">
        <ScrollBox label="How it is calculated">
          <Table size="small" aria-label="How it is calculated">
            <TableHead><TableRow><TableCell>Result</TableCell><TableCell align="right">Figure</TableCell><TableCell>Formula</TableCell></TableRow></TableHead>
            <TableBody>
              {results.map((r) => (
                <TableRow key={r.key}>
                  <TableCell>{r.label}{r.note && <Typography variant="caption" component="div" color="text.secondary">{r.note}</Typography>}</TableCell>
                  <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>{formatUnit(r.value, r.unit, currency)}</TableCell>
                  <TableCell sx={{ minWidth: 200 }}>{r.formula}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      </Card>
    </Stack>
  );
}

/** The figures somebody types beside what comes of them. */
function Sheet({ model, source, plan, go, onSaved }: Readonly<{ model: ModelBody; source: Source; plan?: Plan; go: Go; onSaved: (plan: Plan) => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const copy = useRef(false);
  const [saving, setSaving] = useState<{ values: Record<string, number>; copy: boolean } | null>(null);
  const schema = useMemo(() => {
    const figure = y.number().typeError('Enter a number').required('Enter a number').min(-1e12, 'This number is too large').max(1e12, 'This number is too large');
    return y.object({ values: y.object(Object.fromEntries(model.inputs.map((i) => [i.key, figure]))) });
  }, [model]);
  const form = useSchemaForm(schema, {
    defaultValues: { values: Object.fromEntries(model.inputs.map((i) => [i.key, String(plan?.values[i.key] ?? i.value)])) as Record<string, string> },
    onSubmit: ({ values }) => setSaving({ values: values as Record<string, number>, copy: copy.current }),
  });
  const typed = useWatch({ control: form.control, name: 'values' }) as Record<string, string>;
  const { data, error, whole } = useCalculated(source, typed);
  const currency = plan ? plan.currency : orgCurrency();
  const remove = async (p: Plan) => {
    if (!(await confirm({ title: 'Delete this plan?', message: `“${p.name}” is gone for everyone.`, confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await request(analyticsApi(org.slug, `planner/plans/${p.id}`), { method: 'DELETE' });
      notifySuccess('Plan deleted.');
      go({ tab: 'plans' });
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Box sx={{ display: 'grid', gap: 2, alignItems: 'start', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(260px, 1fr) minmax(0, 3fr)' } }}>
      <Card title="Your figures">
        <Form form={form} label="Your figures">
          {model.inputs.map((i) => <FormNumber key={i.key} name={`values.${i.key}`} label={`${i.label}${UNIT[i.unit]}`} hint={i.hint || undefined} slotProps={{ htmlInput: { step: 'any' } }} />)}
          {(!plan || plan.mayChange) && <FormSubmit color="primary" onClick={() => { copy.current = false; }}>{plan ? 'Save changes' : 'Save plan'}</FormSubmit>}
          {plan && <FormSubmit variant="outlined" onClick={() => { copy.current = true; }}>Save a copy</FormSubmit>}
          {plan?.mayChange && <Button color="error" onClick={() => void remove(plan)}>Delete plan</Button>}
        </Form>
      </Card>
      <Stack spacing={1.5} sx={{ minWidth: 0 }} aria-live="polite">
        {!whole && <Alert severity="info">Fill in every figure to calculate.</Alert>}
        {error && <Alert severity="error">{error.message}</Alert>}
        {data && <Figures calculated={data} currency={currency} />}
      </Stack>
      {saving && <PlanDialog values={saving.values} copy={saving.copy} source={source} plan={plan} onClose={() => setSaving(null)} onSaved={onSaved} />}
    </Box>
  );
}

function Calculator({ go }: Readonly<{ go: Go }>) {
  const { org } = usePortal();
  const [params] = useSearchParams();
  const planId = params.get('plan');
  const models = useApi<ModelsAnswer>(planId ? null : analyticsApi(org.slug, 'planner/models'));
  const plan = useApi<Plan>(planId ? analyticsApi(org.slug, `planner/plans/${planId}`) : null);
  const saved = (p: Plan) => { plan.reload(); go({ plan: p.id }); };
  if (planId) {
    return (
      <Stack spacing={2}>
        <Box><Button color="inherit" variant="outlined" onClick={() => go({})}>New plan</Button></Box>
        <Loaded state={plan}>
          {(p) => (
            <>
              <Box>
                <Typography variant="h2">{p.name}</Typography>
                <Typography variant="body2" color="text.secondary">{`${p.modelName}. Made by ${p.madeBy}, changed ${when(p.updatedAt)} by ${p.updatedBy}.`}</Typography>
                {p.notes && <Typography variant="body2" sx={{ mt: 1, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{p.notes}</Typography>}
              </Box>
              <Sheet key={`${p.id}-${p.version}`} model={p.model} source={{ planId: p.id }} plan={p} go={go} onSaved={saved} />
            </>
          )}
        </Loaded>
      </Stack>
    );
  }
  return (
    <Loaded state={models}>
      {(d) => {
        const model = d.models.find((m) => m.id === params.get('model')) ?? d.models[0]!;
        return (
          <Stack spacing={2}>
            <TextField select label="Model" value={model.id} helperText={model.description || undefined} onChange={(e) => go({ model: e.target.value })} sx={{ maxWidth: 480 }}>
              {d.models.map((m) => <MenuItem key={m.id} value={m.id}>{m.name}</MenuItem>)}
            </TextField>
            <Sheet key={model.id} model={model} source={{ modelId: model.id }} go={go} onSaved={saved} />
          </Stack>
        );
      }}
    </Loaded>
  );
}

const PLAN_COLUMNS: Array<DataColumn<PlanRow>> = [
  { field: 'name', header: 'Plan', hideable: false },
  { field: 'modelName', header: 'Model' },
  { field: 'main', header: 'Main figures', value: (p) => p.main.map((r) => `${r.label} ${formatUnit(r.value, r.unit, p.currency)}`).join(', ') },
  { field: 'madeBy', header: 'Made by' },
  { field: 'updatedAt', header: 'Changed', type: 'datetime' },
];

function Plans({ go }: Readonly<{ go: Go }>) {
  const { org } = usePortal();
  const plans = useApi<PlansAnswer>(analyticsApi(org.slug, 'planner/plans'));
  return (
    <Loaded state={plans}>
      {(d) => (
        <DataTable<PlanRow>
          tableId="analytics-growth-plans" ariaLabel="Saved plans" columns={PLAN_COLUMNS} rows={d.plans} getRowId={(p) => p.id} rowLabel={(p) => p.name} onRowClick={(p) => go({ plan: p.id })}
          defaultSort={{ field: 'updatedAt', dir: 'desc' }} searchPlaceholder="Find a plan" emptyText="No saved plans yet. Work one out in the calculator and save it."
        />
      )}
    </Loaded>
  );
}

function Models({ go }: Readonly<{ go: Go }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const models = useApi<ModelsAnswer>(analyticsApi(org.slug, 'planner/models'));
  const [editing, setEditing] = useState<{ model?: PlannerModel; from?: PlannerModel } | null>(null);
  const remove = async (m: PlannerModel) => {
    if (!(await confirm({ title: 'Delete this model?', message: `“${m.name}” can no longer be chosen. Plans made with it stay.`, confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await request(analyticsApi(org.slug, `planner/models/${m.id}`), { method: 'DELETE' });
      notifySuccess('Model deleted.');
      models.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Loaded state={models}>
      {(d) => (
        <Stack spacing={1.5}>
          <Stack direction="row" spacing={2} sx={{ alignItems: 'center', justifyContent: 'space-between' }}>
            <Typography variant="body2" color="text.secondary">A model says which figures are typed, what is calculated from them and which charts are drawn.</Typography>
            {d.mayAdd && <Button variant="contained" sx={{ flexShrink: 0 }} onClick={() => setEditing({})}>New model</Button>}
          </Stack>
          {d.models.map((m) => (
            <Card key={m.id} title={m.name} action={m.ready && <StatusChip label="Comes ready" />}>
              <Typography variant="body2">{m.description}</Typography>
              <Typography variant="caption" color="text.secondary">{`Type: ${m.inputs.map((i) => i.label).join(', ')}. Get: ${m.results.map((r) => r.label).join(', ')}.`}</Typography>
              <Stack direction="row" sx={{ mt: 1, flexWrap: 'wrap', gap: 1 }}>
                <Button color="inherit" variant="outlined" aria-label={`Use ${m.name}`} onClick={() => go({ model: m.id })}>Use</Button>
                {d.mayAdd && <Button color="inherit" aria-label={`Copy ${m.name}`} onClick={() => setEditing({ from: m })}>Copy</Button>}
                {m.mayChange && <Button color="inherit" aria-label={`Change ${m.name}`} onClick={() => setEditing({ model: m })}>Change</Button>}
                {m.mayChange && <Button color="error" aria-label={`Delete ${m.name}`} onClick={() => void remove(m)}>Delete</Button>}
              </Stack>
            </Card>
          ))}
          {editing && <ModelDialog {...editing} onClose={() => setEditing(null)} onSaved={models.reload} />}
        </Stack>
      )}
    </Loaded>
  );
}

/** The growth planner: what it takes to reach a goal, worked out with a model and kept as a plan. */
export function Planner({ title }: Readonly<{ title: string }>) {
  const [, setParams] = useSearchParams();
  const go: Go = ({ tab = 'calculator', plan, model }) => setParams({ selectedtab: tab, ...(plan && { plan }), ...(model && { model }) });
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Type what you know, see what it takes: people, money and time. Save the figures as a plan to come back to." />
      <UrlTabs
        label="Growth planner"
        items={[
          { value: 'calculator', label: 'Calculator', content: <Calculator go={go} /> },
          { value: 'plans', label: 'Saved plans', content: <Plans go={go} /> },
          { value: 'models', label: 'Models', content: <Models go={go} /> },
        ]}
      />
    </Stack>
  );
}
