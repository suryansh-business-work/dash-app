/** Keyword rules: somebody writes one of these words (or comments at all), and gets this answer, with a file or a link if wanted. */
import { canManage, FormCheckboxes, FormDialog, FormRadio, FormSwitch, FormTags, FormText, StatusChip, useApi, useConfirm, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, Empty, Loading, networkName, plural, Problem, useRun } from '../common.tsx';
import { libraryPath, stored, type Library } from '../media/api.ts';
import { ruleSchema } from '../schemas.ts';
import { accountName, fileAddress, removeFrom, saveRule, social, type Accounts, type AutomationView, type Rule, type Totals } from './api.ts';

const TRIGGERS: Record<string, string> = { comment: 'A comment has one of the words', message: 'A direct message has one of the words', welcome: 'Somebody writes their first direct message' };
const ACTIONS: Record<string, string> = { reply: 'Answer under the post', message: 'Send a direct message' };

export function Rules() {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const confirm = useConfirm();
  const [, run] = useRun();
  const list = useApi<{ rules: Rule[] }>(social(org.slug, 'rules'));
  const [editing, setEditing] = useState<Rule | 'new' | null>(null);
  const automation = useApi<AutomationView>(social(org.slug, 'automation'));
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  const remove = async (r: Rule) => {
    if (await confirm({ title: `Remove the rule “${r.name}”?`, confirmLabel: 'Remove', destructive: true })) await run(() => removeFrom(org.slug, 'rules', r.id), 'Rule removed.').then(list.reload);
  };
  return (
    <Stack spacing={2}>
      <Typography variant="body2" color="text.secondary">The first rule that fits answers, once for each comment or message. They work while “Keyword rules” is switched on in the settings, within the limits there.</Typography>
      {automation.data?.settings.rules === false && <Alert severity="warning">Keyword rules are switched off, so no rule answers yet. Switch them on and pick the accounts under Settings.</Alert>}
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
            <Typography variant="body2">{r.any ? 'Every comment' : TRIGGERS[r.trigger]}{r.words.length > 0 && `: ${r.words.join(', ')}`}{r.posts?.length > 0 && ` · only under ${plural(r.posts.length, 'post', 'posts')}`}</Typography>
            <Typography variant="body2" color="text.secondary" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{ACTIONS[r.action]}: {r.text}</Typography>
            {r.link && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>Sends: {r.link}</Typography>}
            {r.public && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>Then under the post: {r.public}</Typography>}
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

const FRESH = { name: '', on: true, trigger: 'comment', words: [] as string[], any: false, posts: [] as string[], exact: false, action: 'reply', text: '', link: '', public: '', accounts: [] as string[], approve: false };

function RuleForm({ rule, onClose, onDone }: Readonly<{ rule: Rule | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const accounts = useApi<Accounts>(social(org.slug, 'accounts'));
  const form = useSchemaForm(ruleSchema, {
    defaultValues: { ...FRESH, ...rule },
    onSubmit: async (v) => {
      const comment = v.trigger === 'comment';
      const action = comment ? v.action : 'message';
      await saveRule(org.slug, rule, {
        ...FRESH, ...v, action, ...(!comment && { any: false, posts: [] }), ...(!(comment && action === 'message') && { public: '' }),
      });
      onDone();
    },
  });
  const trigger = form.watch('trigger');
  const every = trigger === 'comment' && form.watch('any');
  const direct = trigger !== 'comment' || form.watch('action') === 'message';
  const all = accounts.data?.accounts ?? [];
  return (
    <FormDialog title={rule ? 'Change the rule' : 'Add a rule'} submitLabel="Save" maxWidth="sm" onClose={onClose} form={form}>
      <FormText name="name" label="Name" hint="Only your team sees it" />
      <FormRadio name="trigger" label="When" options={choices(TRIGGERS)} />
      {trigger === 'comment' && <FormSwitch name="any" label="Every comment counts, whatever it says" />}
      {trigger !== 'welcome' && !every && <FormTags name="words" label="Words" hint="Type a word or short phrase and press Enter. Big and small letters are the same." />}
      {trigger === 'comment' && <PickPosts />}
      {trigger === 'comment' && <FormRadio name="action" label="Then" options={choices(ACTIONS)} />}
      <FormText name="text" label="Answer" hint="{name}, {first_name}, {handle} and {business} are filled in. {link} stands for the address below; without it the address follows the text." multiline minRows={3} />
      {direct && (
        <>
          <FormText name="link" label="File or page to send (https address)" hint="For example the PDF you promised in the caption." />
          <PickFile onPick={(url) => form.setValue('link', url, { shouldValidate: true })} />
        </>
      )}
      {trigger === 'comment' && direct && <FormText name="public" label="Then say under the post" hint="Only once the message is out, for example: Sent! Check your messages. Empty for nothing." />}
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          {trigger !== 'welcome' && !every && <FormSwitch name="exact" label="Only when they write nothing else" />}
          {all.length > 1 && <FormCheckboxes name="accounts" label="Only for these accounts" hint="None picked: for all that are switched on in the settings" options={all.map((a) => ({ value: a.connection, label: `${accountName(a)} (${networkName(a.network)})` }))} />}
          <FormSwitch name="approve" label="Ask a person before it goes out" />
          <FormSwitch name="on" label="This rule works" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

/** The newest posts to choose from; none picked means every post. */
function PickPosts() {
  const { org } = usePortal();
  const totals = useApi<Totals>(social(org.slug, 'totals'));
  const posts = totals.data?.newest ?? [];
  if (posts.length === 0) return null;
  const options = posts.slice(0, 12).map((p) => ({ value: p.post, label: `${networkName(p.network)}: ${p.text.slice(0, 60) || 'a post without words'}` }));
  return <FormCheckboxes name="posts" label="Only under these posts" hint="None picked: under every post" options={options} row={false} />;
}

/** Puts the public address of a PDF or picture of the media library into the form. */
function PickFile({ onPick }: Readonly<{ onPick: (url: string) => void }>) {
  const { org } = usePortal();
  const [, run] = useRun();
  const library = useApi<Library>(libraryPath(org.slug, { page: 1, everywhere: true, folder: '', kind: '', tag: '', q: '' }));
  const files = (library.data?.files ?? []).filter((f) => stored(f));
  if (files.length === 0) return null;
  return (
    <TextField select label="Or take a file of the media library" value="" onChange={(e) => void run(async () => onPick((await fileAddress(org.slug, e.target.value)).url), 'Its address is filled in.')} helperText="Anyone with the address can open the file.">
      {files.map((f) => <MenuItem key={f.id} value={f.id}>{stored(f)!.name}</MenuItem>)}
    </TextField>
  );
}
