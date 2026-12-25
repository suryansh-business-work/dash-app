/** Keyword rules: somebody writes one of these words, and gets this answer. */
import { canManage, FormCheckboxes, FormDialog, FormRadio, FormSwitch, FormTags, FormText, StatusChip, useApi, useConfirm, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, Empty, Loading, networkName, plural, Problem, useRun } from '../common.tsx';
import { ruleSchema } from '../schemas.ts';
import { accountName, removeFrom, saveRule, social, type Accounts, type Rule } from './api.ts';

const TRIGGERS: Record<string, string> = { comment: 'A comment has one of the words', message: 'A direct message has one of the words', welcome: 'Somebody writes their first direct message' };
const ACTIONS: Record<string, string> = { reply: 'Answer under the post', message: 'Send a direct message' };

export function Rules() {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const confirm = useConfirm();
  const [, run] = useRun();
  const list = useApi<{ rules: Rule[] }>(social(org.slug, 'rules'));
  const [editing, setEditing] = useState<Rule | 'new' | null>(null);
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  const remove = async (r: Rule) => {
    if (await confirm({ title: `Remove the rule “${r.name}”?`, confirmLabel: 'Remove', destructive: true })) await run(() => removeFrom(org.slug, 'rules', r.id), 'Rule removed.').then(list.reload);
  };
  return (
    <Stack spacing={2}>
      <Typography variant="body2" color="text.secondary">The first rule that fits answers, once for each comment or message. They work while “Keyword rules” is switched on in the settings, within the limits there.</Typography>
      {manager && <div><Button variant="contained" onClick={() => setEditing('new')}>Add a rule</Button></div>}
      {list.data.rules.length === 0 && <Empty>No rules yet. For example: who writes “price” under a post gets your price list in a message.</Empty>}
      {list.data.rules.map((r) => (
        <Paper key={r.id} variant="outlined" component="article" aria-label={r.name} sx={{ p: 2 }}>
          <Stack spacing={1}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography sx={{ fontWeight: 600 }}>{r.name}</Typography>
              <StatusChip label={r.on ? 'On' : 'Off'} tone={r.on ? 'good' : 'neutral'} />
              {r.approve && <StatusChip label="Asks first" tone="info" />}
              <Typography variant="caption" color="text.secondary">{plural(r.sentThisWeek, 'answer', 'answers')} this week</Typography>
            </Stack>
            <Typography variant="body2">{TRIGGERS[r.trigger]}{r.words.length > 0 && `: ${r.words.join(', ')}`}</Typography>
            <Typography variant="body2" color="text.secondary" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{ACTIONS[r.action]}: {r.text}</Typography>
            {manager && (
              <Box>
                <Button onClick={() => setEditing(r)} aria-label={`Change ${r.name}`}>Change</Button>
                <Button color="error" onClick={() => remove(r)} aria-label={`Remove ${r.name}`}>Remove</Button>
              </Box>
            )}
          </Stack>
        </Paper>
      ))}
      {editing && <RuleForm rule={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onDone={() => { setEditing(null); list.reload(); }} />}
    </Stack>
  );
}

const FRESH = { name: '', on: true, trigger: 'comment', words: [] as string[], exact: false, action: 'reply', text: '', accounts: [] as string[], approve: false };

function RuleForm({ rule, onClose, onDone }: Readonly<{ rule: Rule | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const accounts = useApi<Accounts>(social(org.slug, 'accounts'));
  const form = useSchemaForm(ruleSchema, {
    defaultValues: { ...FRESH, ...rule },
    onSubmit: async (v) => {
      await saveRule(org.slug, rule, { ...FRESH, ...v, ...(v.trigger !== 'comment' && { action: 'message' }) });
      onDone();
    },
  });
  const trigger = form.watch('trigger');
  const all = accounts.data?.accounts ?? [];
  return (
    <FormDialog title={rule ? 'Change the rule' : 'Add a rule'} submitLabel="Save" maxWidth="sm" onClose={onClose} form={form}>
      <FormText name="name" label="Name" hint="Only your team sees it" />
      <FormRadio name="trigger" label="When" options={choices(TRIGGERS)} />
      {trigger !== 'welcome' && <FormTags name="words" label="Words" hint="Type a word or short phrase and press Enter. Big and small letters are the same." />}
      {trigger === 'comment' && <FormRadio name="action" label="Then" options={choices(ACTIONS)} />}
      <FormText name="text" label="Answer" hint="{name}, {first_name}, {handle} and {business} are filled in." multiline minRows={3} />
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          {trigger !== 'welcome' && <FormSwitch name="exact" label="Only when they write nothing else" />}
          {all.length > 1 && <FormCheckboxes name="accounts" label="Only for these accounts" hint="None picked: for all that are switched on in the settings" options={all.map((a) => ({ value: a.connection, label: `${accountName(a)} (${networkName(a.network)})` }))} />}
          <FormSwitch name="approve" label="Ask a person before it goes out" />
          <FormSwitch name="on" label="This rule works" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
