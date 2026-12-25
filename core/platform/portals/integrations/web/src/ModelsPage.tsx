import {
  DataTable, errorMessage, FormAutocomplete, formatDate, formatDateTime, FormDate, FormDialog, FormText, notifySuccess, notifyWarning, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, type DataColumn, type Tone,
} from '@dashapp/platform-ui';
import { Alert, Box, Button, Card, CircularProgress, Link, Stack, Typography } from '@mui/material';
import { useState } from 'react';
import { aiModelsPath, setAiDefault, setAiLimits, setAiPrice, syncAiModels } from './api.ts';
import { limitsSchema, priceSchema, taskSchema } from './schemas.ts';
import type { AiCatalogue, AiTask, CatalogueModel } from './types.ts';

const KINDS: Record<CatalogueModel['kind'], string> = { text: 'Text', image: 'Pictures', audio: 'Speech and sound', video: 'Video', embedding: 'Embeddings', moderation: 'Content checks', other: 'Other' };
const STATUS: Record<CatalogueModel['status'], [string, Tone]> = { available: ['Available', 'good'], ending: ['Ends soon', 'warn'], ended: ['Switched off', 'bad'], gone: ['No longer offered', 'bad'] };
const SOURCE: Record<string, string> = { provider: 'the provider', list: 'the public price list', own: 'written here' };
const PRICE_LIST = 'https://github.com/BerriAI/litellm/blob/main/model_prices_and_context_window.json';

const dollars = (n: number | null) => (n === null ? '—' : `$${n}`);
const shown = (n: number | null) => (n === null ? '' : String(n));

const COLUMNS: DataColumn<CatalogueModel>[] = [
  {
    field: 'name',
    header: 'Model',
    hideable: false,
    minWidth: 220,
    render: (m) => (
      <Box>
        <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>
          {m.name}
        </Typography>
        {m.warning && (
          <Typography variant="caption" color="warning.main" component="p">
            {m.warning}
            {m.replacement && ` Its successor is ${m.replacement}.`}
          </Typography>
        )}
      </Box>
    ),
  },
  { field: 'model', header: 'Id', hidden: true },
  { field: 'provider', header: 'Provider' },
  { field: 'connectionName', header: 'Connection' },
  { field: 'kind', header: 'Makes', type: 'enum', options: Object.entries(KINDS).map(([value, label]) => ({ value, label })) },
  { field: 'status', header: 'Status', type: 'enum', options: Object.entries(STATUS).map(([value, [label]]) => ({ value, label })), render: (m) => <StatusChip label={STATUS[m.status][0]} tone={STATUS[m.status][1]} /> },
  { field: 'priceIn', header: 'In, per million', type: 'number', render: (m) => dollars(m.priceIn) },
  { field: 'priceOut', header: 'Out, per million', type: 'number', render: (m) => dollars(m.priceOut) },
  { field: 'ends', header: 'Switched off on', type: 'date' },
  { field: 'contextTokens', header: 'Reads (tokens)', type: 'number' },
  { field: 'vision', header: 'Sees pictures', type: 'boolean', hidden: true },
  { field: 'reasoning', header: 'Thinks first', type: 'boolean', hidden: true },
  { field: 'dear', header: 'Dear', type: 'boolean', hidden: true },
];

type Saved = (text: string, warning?: string | null) => void;
type DialogProps<T> = Readonly<{ org: string; item: T; onClose: () => void; onSaved: Saved }>;

const Price = (props: Readonly<{ name: string; label: string; hint: string }>) => <FormText {...props} slotProps={{ htmlInput: { inputMode: 'decimal' } }} />;

/** The organization's own price and end of a model. */
function PriceDialog({ org, item: m, onClose, onSaved }: DialogProps<CatalogueModel>) {
  const read = m.priceSource ? `${dollars(m.priceIn)} in and ${dollars(m.priceOut)} out, from ${SOURCE[m.priceSource]}.` : 'no price is known.';
  const form = useSchemaForm(priceSchema, {
    defaultValues: { input: shown(m.ownPriceIn), output: shown(m.ownPriceOut), ends: m.ownEnds ?? '' },
    onSubmit: async ({ input, output, ends }) => {
      await setAiPrice(org, m.id, { input: input ?? null, output: output ?? null, ends });
      onSaved(`The price of ${m.name} is saved.`);
    },
  });
  return (
    <FormDialog form={form} title={m.name} description={`Now: ${read} What you write here counts instead, for every connection to ${m.provider}. Leave a field blank to take what was read.`} onClose={onClose}>
      <Price name="input" label="Dollars for a million tokens in" hint="What a question costs." />
      <Price name="output" label="Dollars for a million tokens out" hint="What an answer costs." />
      <FormDate name="ends" label="Switched off on" />
    </FormDialog>
  );
}

/** From when on a model is dear, and how long before its end to warn. */
function LimitsDialog({ org, item, onClose, onSaved }: DialogProps<AiCatalogue['limits']>) {
  const form = useSchemaForm(limitsSchema, {
    defaultValues: { dearInput: shown(item.dearInput), dearOutput: shown(item.dearOutput), warnDays: String(item.warnDays) },
    onSubmit: async ({ dearInput, dearOutput, warnDays }) => {
      await setAiLimits(org, { dearInput: dearInput ?? null, dearOutput: dearOutput ?? null, warnDays });
      onSaved('The warnings are saved.');
    },
  });
  return (
    <FormDialog form={form} title="Warnings" description="Nothing is stopped by these: they mark models before somebody chooses them. How much AI people may use is set in the AI portal." onClose={onClose}>
      <Price name="dearOutput" label="Dear from, in dollars for a million tokens out" hint="Blank for no warning." />
      <Price name="dearInput" label="Dear from, in dollars for a million tokens in" hint="Blank for no warning." />
      <FormText name="warnDays" label="Days before a model ends" hint="People are warned from then on." slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
    </FormDialog>
  );
}

/** What happens without a model of its own: for pictures and speech, for chat, and for the other questions. */
function without(t: AiTask, media: string, chat: string, other: string): string {
  if (t.kind !== 'text') return media;
  return t.task === 'chat' ? chat : other;
}

/** The model of one kind of question, and the features that are of it. */
function TaskDialog({ org, item, models, onClose, onSaved }: DialogProps<AiTask> & Readonly<{ models: CatalogueModel[] }>) {
  const usable = models.filter((m) => m.kind === item.kind);
  const media = item.kind !== 'text';
  // Chat answers everything else, and only questions have features.
  const plain = media || item.task === 'chat';
  const form = useSchemaForm(taskSchema, {
    defaultValues: { model: usable.find((m) => m.connection === item.connection && m.model === item.model)?.id ?? '', features: item.features.join('\n') },
    onSubmit: async ({ features }) => {
      const choice = model ? { connection: model.connection, model: model.model } : { connection: '', model: '' };
      await setAiDefault(org, { task: item.task, ...choice, ...(plain ? {} : { features: features.split(/[\n,]/) }) });
      if (model) onSaved(media ? `${item.name}: ${model.name} does it now.` : `${model.name} answers now.`, model.warning);
      else onSaved(`${item.name} has no model of its own now.`);
    },
  });
  const chosen = form.watch('model');
  const model = usable.find((m) => m.id === chosen);
  const blank = without(item, 'Blank: the first connection that can does it.', 'Blank: the model of the default AI connection answers.', 'Blank: the model for chat and writing answers.');
  return (
    <FormDialog form={form} title={item.name} description={item.help} onClose={onClose}>
      <FormAutocomplete name="model" label="Model" options={usable.map((m) => ({ value: m.id, label: `${m.name} · ${m.connectionName}` }))} hint={model?.warning || blank} />
      {!plain && <FormText name="features" label="AI features of this kind" multiline minRows={2} placeholder="crm.score.*" hint="One per line, with the portal in front, as the AI portal names them. A * at the end means all that start so." />}
    </FormDialog>
  );
}

type Open = { kind: 'price'; item: CatalogueModel } | { kind: 'limits' } | { kind: 'task'; item: AiTask } | null;

/** "Dear from $25 out, $5 in: 3 models. Warned 90 days before an end, the next on 1 Feb 2027." */
function summary({ limits, models }: AiCatalogue): string {
  const from = [limits.dearOutput !== null && `$${limits.dearOutput} out`, limits.dearInput !== null && `$${limits.dearInput} in`].filter(Boolean).join(', ');
  const next = models.flatMap((m) => m.ends ?? []).sort()[0];
  return `Dear from ${from || 'no price on'}: ${models.filter((m) => m.dear).length} models. Warned ${limits.warnDays} days before an end${next ? `, the next on ${formatDate(next)}` : ''}.`;
}

/** The models every AI connection can use, what they cost and when they end, and which one answers what. */
export function ModelsPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<AiCatalogue>(aiModelsPath(org.slug));
  const [open, setOpen] = useState<Open>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  if (error) return <Alert severity="error">{errorMessage(error)}</Alert>;
  if (!data) {
    return (
      <Box sx={{ display: 'grid', placeItems: 'center', py: 6 }}>
        <CircularProgress size={24} aria-label="Loading" />
      </Box>
    );
  }
  const { models, connections, limits, defaults, canManage } = data;
  const close = () => setOpen(null);
  const saved: Saved = (text, warning) => {
    close();
    if (warning) notifyWarning(`${text} ${warning}`);
    else notifySuccess(text);
    reload();
  };
  const answers = (t: AiTask) => {
    if (t.model) return models.find((m) => m.connection === t.connection && m.model === t.model)?.name ?? t.model;
    return without(t, 'The first connection that can', 'The model of the default AI connection', 'The same as chat and writing');
  };

  async function sync() {
    setBusy(true);
    setProblem(null);
    try {
      const { results } = await syncAiModels(org.slug);
      const bad = results.filter((r) => r.error);
      if (bad.length > 0) setProblem(bad.map((r) => `${r.name}: ${r.error}`).join(' '));
      else notifySuccess(results.some((r) => r.busy) ? 'The models are being read already.' : 'The models were read.');
    } catch (err) {
      setProblem(errorMessage(err));
    } finally {
      setBusy(false);
      reload();
    }
  }

  return (
    <Stack spacing={2.5}>
      <SectionHeader title={title} description="What the models of your AI connections cost, when one is switched off, and which one answers which kind of question. Prices are in US dollars, as the providers charge." />
      {problem && (
        <Alert severity="error" onClose={() => setProblem(null)}>
          {problem}
        </Alert>
      )}
      {connections.length === 0 ? (
        <Typography color="text.secondary">No AI provider is connected yet. Add one under Connections, AI.</Typography>
      ) : (
        <>
          <Box component="section" aria-label="Which model answers what" sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(min(260px, 100%), 1fr))' }}>
            {defaults.map((t) => (
              <Card key={t.task} variant="outlined" sx={{ p: 1.5 }}>
                <Stack direction="row" sx={{ justifyContent: 'space-between', alignItems: 'center', gap: 1 }}>
                  <Typography variant="subtitle2" component="h2">
                    {t.name}
                  </Typography>
                  {canManage && (
                    <Button size="small" onClick={() => setOpen({ kind: 'task', item: t })} aria-label={`Choose the model: ${t.name}`}>
                      Choose
                    </Button>
                  )}
                </Stack>
                <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>
                  {answers(t)}
                </Typography>
                {t.warning && (
                  <Typography variant="caption" color="warning.main" component="p">
                    {t.warning}
                  </Typography>
                )}
                <Typography variant="caption" color="text.secondary" component="p">
                  {t.features.length > 0 ? t.features.join(', ') : t.help}
                </Typography>
              </Card>
            ))}
          </Box>
          <Box component="ul" aria-label="Connections" sx={{ m: 0, pl: 2 }}>
            {connections.map((c) => (
              <Typography key={c.id} component="li" variant="body2" color={c.error ? 'error' : 'text.secondary'}>
                {c.name} ({c.provider}): {c.error || (c.at ? `${c.count} models, read ${formatDateTime(c.at)}` : 'not read yet')}
              </Typography>
            ))}
          </Box>
          <DataTable<CatalogueModel>
            tableId="integrations.ai-models"
            ariaLabel="AI models"
            columns={COLUMNS}
            rows={models}
            getRowId={(m) => m.id}
            rowLabel={(m) => m.name}
            rowTone={(m) => (m.warning ? 'warn' : undefined)}
            onRowClick={canManage ? (item) => setOpen({ kind: 'price', item }) : undefined}
            searchPlaceholder="Name, id or provider"
            emptyText="No models were read yet."
            toolbarActions={
              canManage && (
                <>
                  <Button size="small" onClick={() => setOpen({ kind: 'limits' })}>
                    Warnings
                  </Button>
                  <Button size="small" variant="outlined" disabled={busy} onClick={() => void sync()}>
                    Read models now
                  </Button>
                </>
              )
            }
          />
          <Typography variant="caption" color="text.secondary">
            {summary(data)} Prices the provider does not tell come from the{' '}
            <Link href={PRICE_LIST} target="_blank" rel="noreferrer">
              public price list
            </Link>
            .
          </Typography>
        </>
      )}
      {open?.kind === 'price' && <PriceDialog org={org.slug} item={open.item} onClose={close} onSaved={saved} />}
      {open?.kind === 'limits' && <LimitsDialog org={org.slug} item={limits} onClose={close} onSaved={saved} />}
      {open?.kind === 'task' && <TaskDialog org={org.slug} item={open.item} models={models} onClose={close} onSaved={saved} />}
    </Stack>
  );
}
