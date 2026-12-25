import { FormAutocomplete, FormDialog, FormNumber, FormRows, FormSelect, FormSwitch, FormText, notifySuccess, orgCurrency, request, rules, usePortal, useSchemaForm, useWatch, y, type AnyForm, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import { analyticsApi } from './api.ts';
import { halves } from './Shared.tsx';
import type { ModelBody, Plan, PlannerModel } from './teamApi.ts';

const planSchema = y.object({
  name: y.string().trim().required('Give the plan a name').max(80),
  notes: rules.text(2000),
  currency: y.string().trim().uppercase().default('').matches(/^[A-Z]{3}$/, { message: 'Use three letters, like EUR', excludeEmptyString: true }),
});

/** What a new plan is made from: a model, or the model another plan keeps. */
export type Source = { modelId: string } | { planId: string };

type PlanProps = Readonly<{ values: Record<string, number>; source: Source; plan?: Plan; copy: boolean; onClose: () => void; onSaved: (plan: Plan) => void }>;

/** Keeps the figures under a name: a new plan, a copy, or a change of the plan that is open. */
export function PlanDialog({ values, source, plan, copy, onClose, onSaved }: PlanProps) {
  const { org } = usePortal();
  const change = plan && !copy ? plan : null;
  const form = useSchemaForm(planSchema, {
    defaultValues: { name: copy ? `Copy of ${plan!.name}` : plan?.name ?? '', notes: plan?.notes ?? '', currency: plan ? plan.currency : orgCurrency() },
    onSubmit: async (body) => {
      const path = change ? `planner/plans/${change.id}` : 'planner/plans';
      const saved = await request<Plan>(analyticsApi(org.slug, path), { method: change ? 'PUT' : 'POST', body: change ? { ...body, values, version: change.version } : { ...body, values, ...source } });
      notifySuccess('Plan saved.');
      onClose();
      onSaved(saved);
    },
  });
  const title = change ? 'Save changes' : copy ? 'Save a copy' : 'Save plan';
  return (
    <FormDialog title={title} description="Everybody who may open this page sees saved plans. You, owners and admins can change yours." submitLabel={title} maxWidth="xs" form={form} onClose={onClose}>
      <FormText name="name" label="Name" placeholder="Like Second half of 2027" />
      <FormText name="currency" label="Currency" hint="Three letters, like EUR. Empty shows plain figures." slotProps={{ htmlInput: { maxLength: 3 } }} />
      <FormText name="notes" label="Notes" hint="What the figures rest on." multiline minRows={2} />
    </FormDialog>
  );
}

const key = y.string().trim().required('Give it a name').matches(/^[a-z][a-z0-9_]*$/, 'Start with a small letter, then small letters, digits and _').max(40);
const label = y.string().trim().required('Fill this in').max(80);
const unit = y.string().oneOf(['number', 'money', 'percent']).required();
const modelSchema = y.object({
  name: label,
  description: rules.text(300),
  inputs: y.array(y.object({ key, label, unit, value: y.number().typeError('Enter a number').required('Enter a number').min(-1e12).max(1e12), hint: rules.text(200) })).defined(),
  results: y.array(y.object({ key, label, unit, formula: y.string().trim().required('Write how it is calculated').max(500), note: rules.text(200), main: y.boolean().defined() })).defined(),
  charts: y.array(y.object({
    title: label,
    kind: y.string().oneOf(['year', 'compare']).required(),
    of: y.array(y.string().defined()).min(1, 'Choose at least one').max(8, 'Choose at most 8').defined(),
    start: y.string().defined().when('kind', ([kind], s) => (kind === 'year' ? s : s.transform(() => ''))),
  })).defined(),
});
const UNITS = [{ value: 'number', label: 'Number' }, { value: 'money', label: 'Money' }, { value: 'percent', label: 'Percent' }];
const KINDS = [{ value: 'compare', label: 'Side by side' }, { value: 'year', label: 'A year, added up by month' }];
const newInput = () => ({ key: '', label: '', unit: 'number', value: '0', hint: '' });
const newResult = () => ({ key: '', label: '', unit: 'number', formula: '', note: '', main: false });
const newChart = () => ({ title: '', kind: 'compare', of: [] as string[], start: '' });

/** The inputs and results as they are being written, for the charts to choose from. */
function ChartFields({ form, nameOf, index }: Readonly<{ form: AnyForm; nameOf: (field: string) => string; index: number }>) {
  const [inputs, results, charts] = useWatch({ control: form.control, name: ['inputs', 'results', 'charts'] }) as [ModelBody['inputs'], ModelBody['results'], ModelBody['charts']];
  const figures = [...inputs, ...results].filter((f) => f.key && f.label).map((f) => ({ value: f.key, label: f.label }));
  return (
    <Stack spacing={1.5}>
      <Box sx={halves}>
        <FormText name={nameOf('title')} label="Title" />
        <FormSelect name={nameOf('kind')} label="Shows" options={KINDS} />
      </Box>
      <FormAutocomplete multiple name={nameOf('of')} label="Figures" options={figures} hint="Figures of one unit: all money, all numbers or all percent." />
      {charts[index]?.kind === 'year' && <FormSelect name={nameOf('start')} label="Starts from" none="Zero" options={figures} hint="Like the money spent before the first month." />}
    </Stack>
  );
}

/** Writing a model: what somebody types, what is calculated from it, and what is drawn. `from` copies one. */
export function ModelDialog({ model, from, onClose, onSaved }: Readonly<{ model?: PlannerModel; from?: PlannerModel; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const start = model ?? from;
  const form = useSchemaForm(modelSchema, {
    defaultValues: {
      name: model?.name ?? (from ? `Copy of ${from.name}` : ''),
      description: start?.description ?? '',
      inputs: start?.inputs.map((i) => ({ ...i, value: String(i.value) })) ?? [newInput()],
      results: start?.results ?? [{ ...newResult(), main: true }],
      charts: start?.charts ?? [],
    },
    onSubmit: async (body) => {
      const path = model ? `planner/models/${model.id}` : 'planner/models';
      await request(analyticsApi(org.slug, path), { method: model ? 'PUT' : 'POST', body: { version: model?.version ?? 0, model: body } });
      notifySuccess('Model saved.');
      onClose();
      onSaved();
    },
  });
  return (
    <FormDialog
      title={model ? `Change ${model.name}` : 'New model'} submitLabel="Save model" maxWidth="md" form={form} onClose={onClose}
      description="Plans that are saved keep the model they were made with, so a change here never changes them."
    >
      <FormText name="name" label="Name" />
      <FormRows name="inputs" label="Input" addLabel="Add an input" newRow={newInput} min={1} max={20} reorderable>
        {(nameOf) => (
          <Stack spacing={1.5}>
            <Box sx={halves}>
              <FormText name={nameOf('label')} label="Label" />
              <FormText name={nameOf('key')} label="Name in formulas" placeholder="order_value" />
              <FormSelect name={nameOf('unit')} label="Unit" options={UNITS} />
              <FormNumber name={nameOf('value')} label="Starts with" slotProps={{ htmlInput: { step: 'any' } }} />
            </Box>
            <FormText name={nameOf('hint')} label="Hint" />
          </Stack>
        )}
      </FormRows>
      <FormRows name="results" label="Result" addLabel="Add a result" newRow={newResult} min={1} max={30} reorderable>
        {(nameOf) => (
          <Stack spacing={1.5}>
            <Box sx={halves}>
              <FormText name={nameOf('label')} label="Label" />
              <FormText name={nameOf('key')} label="Name in formulas" placeholder="customers" />
            </Box>
            <FormText name={nameOf('formula')} label="Formula" placeholder="ceil(revenue / order_value)" hint="Names of inputs and of results above, + - * / and brackets, ceil, floor, round, min and max. A percentage of 20 counts as 0.2." />
            <Box sx={halves}>
              <FormSelect name={nameOf('unit')} label="Unit" options={UNITS} />
              <FormText name={nameOf('note')} label="What it means" />
            </Box>
            <FormSwitch name={nameOf('main')} label="Show it large" />
          </Stack>
        )}
      </FormRows>
      <MoreFields title={t('Charts')} defaultExpanded={Boolean(start?.charts?.length)}>
        <Stack spacing={2}>
          <FormRows name="charts" label="Chart" addLabel="Add a chart" newRow={newChart} max={6} reorderable>
            {(nameOf, index) => <ChartFields form={form} nameOf={nameOf} index={index} />}
          </FormRows>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Description')}>
        <Stack spacing={2}>
          <FormText name="description" label="What it answers" multiline minRows={2} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
