/** Writing a prompt: its placeholders and length while typing, and what an AI feature needs to stay in it. */
import { Card, FormDialog, FormSelect, FormText, type PortalRecord, StatusChip, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { saveRecord, str } from './api.ts';
import { count, useCategories, useIsAdmin } from './common.tsx';
import { PromptText } from './promptParts.tsx';
import { promptSchema } from './schemas.ts';

const PLACEHOLDER = /\{\{\s*([A-Za-z0-9_]+)\s*\}\}/g;
/** The placeholder names in a prompt, each once, as the server reads them: letters, digits and underscores. */
export const placeholdersOf = (text: string): string[] => [...new Set([...text.matchAll(PLACEHOLDER)].map((m) => m[1]!))];
/** About four characters a token. */
export const tokensOf = (text: string): number => Math.ceil([...text.trim()].length / 4);

const valuesOf = (p: PortalRecord | null, category: string) => {
  const v = p?.values ?? {};
  return {
    title: str(v.title), kind: v.kind === 'feature' ? 'feature' : 'library', key: str(v.key), role: v.role === 'user' ? 'user' : 'system',
    category: str(v.category) || category, description: str(v.description), model: str(v.model), status: v.status === 'approved' ? 'approved' : 'draft',
    tags: Array.isArray(v.tags) ? v.tags.join(', ') : '', prompt: str(v.prompt),
  };
};

/** Live notes under the text: its placeholders, its length, and what is missing. */
function TextNotes({ text, required }: Readonly<{ text: string; required: readonly string[] }>) {
  const has = placeholdersOf(text);
  const lost = required.filter((name) => !has.includes(name));
  return (
    <Stack spacing={1}>
      <Stack direction="row" sx={{ gap: 0.75, flexWrap: 'wrap', alignItems: 'center' }}>
        <Typography variant="caption" color="text.secondary">{`${count(tokensOf(text))} tokens or so. ${has.length ? 'Filled in on each call:' : 'No placeholders: write {{name}} for a part that changes on each call.'}`}</Typography>
        {has.map((name) => <StatusChip key={name} label={name} tone="info" />)}
      </Stack>
      {lost.length > 0 && <Alert severity="warning">{`Keep ${lost.map((name) => `{{${name}}}`).join(', ')}: the AI feature fills this in.`}</Alert>}
    </Stack>
  );
}

/** The text with the values that are filled in; a placeholder without one stays as it is written. */
export const filledIn = (text: string, vars: Readonly<Record<string, string>>): string =>
  text.replaceAll(PLACEHOLDER, (whole, name: string) => vars[name] || whole);

/** What the model gets, beside the text while it is written, with values to try. */
function LivePreview({ text }: Readonly<{ text: string }>) {
  const [vars, setVars] = useState<Record<string, string>>({});
  return (
    <Card title="What the model gets">
      <Stack spacing={1.5}>
        {placeholdersOf(text).map((name) => <TextField key={name} size="small" label={`Try ${name}`} value={vars[name] ?? ''} onChange={(e) => setVars({ ...vars, [name]: e.target.value })} />)}
        <PromptText text={filledIn(text, vars) || 'Write the prompt to see it here.'} label="Preview" />
      </Stack>
    </Card>
  );
}

type Props = Readonly<{
  record: PortalRecord | null;
  /** The placeholders its AI feature fills in. */
  required?: readonly string[];
  onDone: (p: PortalRecord) => void;
  onClose: () => void;
}>;

/** A new prompt, or a change to one (`record`). */
export function PromptDialog({ record, required = [], onDone, onClose }: Props) {
  const { org } = usePortal();
  const admin = useIsAdmin();
  const categories = useCategories();
  const form = useSchemaForm(promptSchema(!record), {
    defaultValues: valuesOf(record, categories.initial('general')),
    onSubmit: async (values) => onDone(await saveRecord(org.slug, 'prompts', values, record)),
  });
  const [kind, category, prompt] = form.watch(['kind', 'category', 'prompt']);
  const feature = kind === 'feature';
  return (
    <FormDialog
      title={record ? `Change ${str(record.values.title)}` : 'New prompt'}
      description={record && feature ? 'An AI feature sends this prompt: what you save is used from its next call.' : undefined}
      maxWidth="lg"
      onClose={onClose}
      form={form}
    >
      <FormText name="title" label="Title" required />
      {!record && admin && <FormSelect name="kind" label="Who uses it" options={[{ value: 'library', label: 'People, from the library' }, { value: 'feature', label: 'An AI feature, by its key' }]} />}
      {!record && feature && <FormText name="key" label="Key" hint="What the feature reads it by, e.g. support.reply.system" />}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'repeat(2, minmax(0, 1fr))' }, alignItems: 'start' }}>
        <Stack spacing={1}>
          <FormText name="prompt" label="Prompt" hint="Write {{placeholders}} for the parts filled in on each call." required multiline minRows={8} />
          <TextNotes text={prompt} required={required} />
        </Stack>
        <LivePreview text={prompt} />
      </Box>
      <MoreFields title={t('Category and status')}>
        <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 2 }}>
          <FormSelect name="category" label="Category" options={categories.offered(category)} />
          <FormSelect name="role" label="Turn" options={[{ value: 'system', label: 'System: rules for the model' }, { value: 'user', label: 'User: what is asked' }]} />
          <FormSelect name="status" label="Status" options={[{ value: 'draft', label: 'Draft' }, { value: 'approved', label: 'Approved' }]} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="description" label="What it is for" multiline minRows={2} />
          <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 2 }}>
            <FormText name="model" label="Best with" hint="A model id, e.g. gpt-4o-mini" />
            <FormText name="tags" label="Tags" hint="Separated by commas" />
          </Stack>
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
