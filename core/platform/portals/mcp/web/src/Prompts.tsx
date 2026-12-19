/** Ready-made prompts: pick one, fill in its values, copy the finished text into an AI app. */
import { Card, Empty, Form, FormSubmit, FormText, Loading, msg, Problem, SectionHeader, sectionPath, StatusChip, t, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { api, type Prompt, type PromptList, type PromptPart } from './api.ts';
import { CopyText } from './parts.tsx';

type Asked = Extract<PromptPart, { value: string }>;
const asks = (part: PromptPart): part is Asked => 'value' in part;

/** The values a prompt asks for, each once. */
export const askedOf = (prompt: Prompt): Asked[] => prompt.parts.filter(asks).filter((p, i, all) => all.findIndex((x) => x.value === p.value) === i);

/** The text with what was filled in; a needed value that is still empty shows as `<name>`. */
export function textOf(prompt: Prompt, given: Readonly<Record<string, string>>): string {
  return prompt.parts.map((p) => (asks(p) ? given[p.value]?.trim() || p.fallback || `<${p.value}>` : p.text)).join('');
}

const nameOf = (value: string) => value.charAt(0).toUpperCase() + value.slice(1).replaceAll('_', ' ');

function UseDialog({ prompt, onClose }: Readonly<{ prompt: Prompt; onClose: () => void }>) {
  const asked = askedOf(prompt);
  const [text, setText] = useState(asked.length === 0 ? textOf(prompt, {}) : '');
  // The fields are numbered: a value may have any name, also one a form library reads as a path.
  const schema = y.object(Object.fromEntries(asked.map((a, i) => {
    const field = y.string().trim().max(4000, msg('At most 4000 characters.')).defined();
    return [`v${i}`, a.fallback ? field : field.required(msg('Fill this in.'))];
  })));
  const form = useSchemaForm(schema, {
    defaultValues: Object.fromEntries(asked.map((_, i) => [`v${i}`, ''])),
    onSubmit: (values) => setText(textOf(prompt, Object.fromEntries(asked.map((a, i) => [a.value, String(values[`v${i}`])])))),
  });
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="prompt-title">
      <DialogTitle id="prompt-title">{prompt.name}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={2}>
          {prompt.about && <Typography variant="body2">{prompt.about}</Typography>}
          {asked.length > 0 && (
            <Form form={form} label={t('What to fill in')}>
              {asked.map((a, i) => (
                <FormText key={a.value} name={`v${i}`} label={nameOf(a.value)} multiline maxRows={8} hint={a.fallback ? t('Empty: {{text}}', { text: a.fallback }) : undefined} />
              ))}
              <Box><FormSubmit>{t('Make the text')}</FormSubmit></Box>
            </Form>
          )}
          {text && (
            <Box>
              <Typography variant="caption" color="text.secondary">{t('Copy this into Claude, ChatGPT or another app that is connected to the portal.')}</Typography>
              <CopyText label={t('Prompt')} text={text} />
            </Box>
          )}
        </Stack>
      </DialogContent>
      <DialogActions><Button variant="contained" color="inherit" onClick={onClose}>{t('Close')}</Button></DialogActions>
    </Dialog>
  );
}

function Group({ title, prompts, onPick }: Readonly<{ title: string; prompts: Prompt[]; onPick: (p: Prompt) => void }>) {
  if (prompts.length === 0) return null;
  return (
    <Box component="section" aria-label={title}>
      <Typography variant="h2" component="h2" sx={{ mb: 1 }}>{title}</Typography>
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 280px), 1fr))' }}>
        {prompts.map((p) => (
          <Card key={p.id}>
            <Stack spacing={1} sx={{ height: 1, alignItems: 'flex-start' }}>
              <Typography sx={{ fontWeight: 650, overflowWrap: 'anywhere' }}>{p.name}</Typography>
              <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1 }}>{p.about}</Typography>
              {p.portal && <StatusChip label={t('Needs the MCP portal connected')} />}
              <Button variant="outlined" color="inherit" sx={{ minHeight: 44 }} onClick={() => onPick(p)} aria-label={t('Use "{{name}}"', { name: p.name })}>{t('Use')}</Button>
            </Stack>
          </Card>
        ))}
      </Box>
    </Box>
  );
}

export function Prompts({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<PromptList>(api(org.slug, 'prompts'));
  const [q, setQ] = useState('');
  const [open, setOpen] = useState<Prompt | null>(null);
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const found = (data?.items ?? []).filter((p) => words.every((w) => `${p.name} ${p.about}`.toLowerCase().includes(w)));
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description={t('Instructions for common jobs that name the right tools and say when to ask you.')}
        actions={data?.manage && <Button variant="contained" color="inherit" component={RouterLink} to={sectionPath(org.slug, 'prompts')}>{t('Write your own')}</Button>}
      />
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : (
        <>
          <TextField size="small" label={t('Search')} value={q} onChange={(e) => setQ(e.target.value)} sx={{ maxWidth: 360 }} />
          {found.length === 0 && <Empty>{t('Nothing matches.')}</Empty>}
          <Group title={org.name} prompts={found.filter((p) => p.own)} onPick={setOpen} />
          <Group title={t('From DashApp')} prompts={found.filter((p) => !p.own)} onPick={setOpen} />
        </>
      )}
      {open && <UseDialog prompt={open} onClose={() => setOpen(null)} />}
    </Stack>
  );
}
