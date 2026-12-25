/**
 * Writing a message by hand: an email, an SMS or a WhatsApp message, typed or from a template (the organization's own,
 * or one the WhatsApp provider approved), now or at a set time. "Check and preview" asks the server who gets it, what
 * is wrong and what it looks like; only a checked message can be sent.
 */
import {
  ApiError, Card, Form, formatDateTime, formatMoney, FormDateTime, FormSubmit, FormText, notifySuccess, rules, SectionHeader, sectionPath, useApi, useConfirm, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink, useSearchParams } from 'react-router-dom';
import { categoryLabel, count, Loading, Problem } from './common.tsx';
import { checkMessage, sendMessage, type Channel, type ComposeCheck } from './deskApi.ts';
import { type OwnMailboxes, ownMailboxesPath } from './mailboxApi.ts';
import { atFields, bodyOf, emptyDraft, MessageFields, messageSchema, Preview, TYPED, useSources } from './MessageFields.tsx';
import { LONG_MAX } from './schemas.ts';

const LOGS: Record<Channel, string> = { email: 'email-logs', whatsapp: 'whatsapp-logs', sms: 'messages' };

const statusWord: Record<string, string> = { queued: 'on the way', scheduled: 'scheduled', held: 'on hold', skipped: 'skipped', failed: 'failed' };
/** What became of the messages just written ("2 on the way · 1 skipped"). */
export const sentLine = (counts: Record<string, number>) => Object.entries(counts).map(([s, n]) => `${count(n)} ${statusWord[s] ?? s}`).join(' · ');

export const people = (n: number) => `${count(n)} ${n === 1 ? 'person' : 'people'}`;

function Result({ result, channel }: Readonly<{ result: ComposeCheck; channel: Channel }>) {
  const left = result.optedOut.length;
  return (
    <Stack spacing={1.5}>
      {result.ready && (
        <Alert severity={result.reach ? 'success' : 'warning'}>
          {result.reach ? `Ready for ${people(result.reach)}` : 'Nobody would get this'}
          {result.sendAt && `, on ${formatDateTime(result.sendAt)}`}
        </Alert>
      )}
      {result.warnings.map((w) => <Alert key={w} severity="warning">{w}</Alert>)}
      <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
        Sent as {categoryLabel(result.category)}
        {result.cost !== null && ` · Costs about ${formatMoney(result.cost)}`}
        {result.room !== null && ` · ${count(result.room)} more fit in the daily limit`}
        {result.duplicates > 0 && ` · ${count(result.duplicates)} written twice, sent once`}
      </Typography>
      {left > 0 && <Alert severity="info">{people(left)} opted out and will not get it: {result.optedOut.slice(0, 5).join(', ')}{left > 5 && ` and ${count(left - 5)} more`}</Alert>}
      <Preview channel={channel} look={result.preview} />
    </Stack>
  );
}

const composeSchema = messageSchema.shape({
  to: rules.text(LONG_MAX).required('Say who gets it'),
  subject: rules.text().when(['channel', 'start'], { is: (channel: string, start: string) => channel === 'email' && start === TYPED, then: (s) => s.required('Write a subject') }),
  body: y.string().default('').max(LONG_MAX).when('start', { is: TYPED, then: (s) => s.required('Write a message') }),
});

export function Compose({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [params] = useSearchParams();
  const asked = params.get('approved');
  const [checked, setChecked] = useState<{ of: string; result: ComposeCheck } | null>(null);
  const form = useSchemaForm(composeSchema, {
    defaultValues: emptyDraft(asked ? { channel: 'whatsapp', start: `approved:${asked}` } : {}),
    // The other button, after the check, sends it.
    onSubmit: async (values, intent) => {
      const body = bodyOf(values, sources);
      try {
        if (intent === 'continue') {
          const { counts } = await sendMessage(org.slug, body);
          notifySuccess(`${sentLine(counts)}.`);
          form.reset(emptyDraft({ channel: values.channel }));
          return;
        }
        const of = JSON.stringify(form.getValues());
        const result = await checkMessage(org.slug, body);
        setChecked({ of, result });
        if (!result.ready) throw new ApiError(422, 'Not ready yet. What is wrong is written under the fields.', result.errors);
      } catch (e) {
        throw e instanceof ApiError ? new ApiError(e.status, e.message, atFields(e.fields, values.vars, sources)) : e;
      }
    },
  });
  const draft = form.watch();
  const sources = useSources(org.slug, draft);
  const { channel } = draft;
  const email = channel === 'email';
  // Without an answer an email goes the usual way, so nothing waits for it.
  const own = useApi<OwnMailboxes>(email ? ownMailboxesPath(org.slug) : null);
  const mine = own.data?.items.find((m) => m.usual && m.state === 'connected')?.address;
  // A change makes the last check worthless.
  const result = checked?.of === JSON.stringify(draft) ? checked.result : null;
  const send = async (r: ComposeCheck) => {
    const when = r.sendAt ? `It goes out on ${formatDateTime(r.sendAt)}. You can cancel it before that.` : 'It goes out now and cannot be taken back.';
    if (await confirm({ title: `Send to ${people(r.reach)}?`, message: when, confirmLabel: r.sendAt ? 'Schedule' : 'Send' })) await form.submit(undefined, 'continue');
  };

  if (sources.error) return <Problem error={sources.error} retry={sources.retry} />;
  if (!sources.ready) return <Loading />;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Everyone gets a message of their own, so nobody sees who else got it. Opt-outs and sending rules always hold."
        actions={<Button component={RouterLink} to={sectionPath(org.slug, LOGS[channel])}>See what was sent</Button>}
      />
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' }, gap: 2, alignItems: 'start' }}>
        <Card title="Message">
          <Form form={form}>
            <MessageFields form={form} sources={sources} copies mine={mine}>
              <FormText size="small" name="to" label="To" hint={email ? 'Addresses, separated by commas or lines; at most 200.' : 'Numbers with their country code, separated by commas or lines; at most 200.'} multiline maxRows={6} />
            </MessageFields>
            <FormDateTime size="small" name="sendAt" label="Send at (optional)" hint="Leave it empty to send now." />
            <FormSubmit color="primary" variant={result?.ready ? 'outlined' : 'contained'} busyLabel="One moment…" sx={{ alignSelf: 'flex-start' }}>Check and preview</FormSubmit>
          </Form>
        </Card>
        <Card title="Preview">
          {result ? (
            <Stack spacing={2}>
              <Result result={result} channel={channel} />
              {result.ready && result.reach > 0 && (
                <Button variant="contained" onClick={() => void send(result)} disabled={form.busy} sx={{ alignSelf: 'flex-start' }}>
                  {result.sendAt ? 'Schedule for' : 'Send to'} {people(result.reach)}
                </Button>
              )}
            </Stack>
          ) : (
            <Typography variant="body2" color="text.secondary">
              Check the message to see who gets it, what it costs and what it looks like. Templates are under <Link component={RouterLink} to={sectionPath(org.slug, email ? 'email-templates' : 'templates')}>templates</Link>.
            </Typography>
          )}
        </Card>
      </Box>
    </Stack>
  );
}
