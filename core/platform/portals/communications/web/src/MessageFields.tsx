/**
 * The fields of one message, shared by New message and Campaigns: how it is sent, where its text comes from (typed,
 * one of the organization's templates, or one the WhatsApp provider approved), the values it needs and its files.
 */
import { type AnyForm, type FileValue, FormField, FormRecordInput, FormSelect, FormText, HtmlPreview, type InferType, rules, useApi, usePortal, y } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import FormHelperText from '@mui/material/FormHelperText';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { categoryLabel } from './common.tsx';
import { useConnections } from './Connected.tsx';
import { cataloguePath, composePath, type Catalogue, type Channel, type ChatLook, type ComposeBody, type ComposeOptions, type EmailLook, type ProviderTemplate, type TemplateOffer } from './deskApi.ts';
import { LONG_MAX } from './schemas.ts';
import { WhatsappBubble } from './WhatsappBubble.tsx';

const CHANNELS: Array<[Channel, string]> = [['email', 'Email'], ['whatsapp', 'WhatsApp'], ['sms', 'SMS']];
const CATEGORIES = ['transactional', 'service', 'notification', 'support', 'billing', 'legal', 'marketing', 'internal'];
/** Where the text comes from: typed here, `own:<id>` (our template) or `approved:<id>` (the provider's). */
export const TYPED = 'typed';

/** A message while someone writes it: every text of it, and the values of the template it starts from. */
export const messageSchema = y.object({
  channel: y.string<Channel>().defined(),
  start: y.string().defined(),
  to: rules.text(LONG_MAX),
  category: y.string().defined(),
  subject: rules.text(),
  body: y.string().default('').max(LONG_MAX),
  fragment: y.string().default(''),
  cc: rules.text(LONG_MAX),
  bcc: rules.text(LONG_MAX),
  replyTo: rules.text(),
  mediaUrl: rules.text(2000),
  connection: y.string().default(''),
  sendAt: y.string().default(''),
  vars: y.mixed<Record<string, string>>().defined(),
  files: y.array(y.mixed<FileValue>().defined()).defined(),
});
export type Draft = InferType<typeof messageSchema>;
export const emptyDraft = (more: Partial<Draft> = {}): Draft => ({
  channel: 'email', start: TYPED, to: '', category: 'transactional', subject: '', body: '', fragment: '', cc: '', bcc: '', replyTo: '', mediaUrl: '', connection: '', sendAt: '', vars: {}, files: [], ...more,
});

/** A saved message as the form writes it. */
export function draftOf({ approved, template, ...message }: ComposeBody): Draft {
  const start = approved ? `approved:${approved}` : template ? `own:${template}` : TYPED;
  return emptyDraft({ ...message, start });
}

/** The server's messages at the fields of the form: what is chosen to start from, and each value that is empty. */
export function atFields({ template, approved, vars, ...errors }: Record<string, string>, values: Record<string, string>, { variables }: ReturnType<typeof useSources>): Record<string, string> {
  const empty = vars ? variables.filter((v) => !values[v.key]?.trim()) : [];
  const start = template ?? approved;
  return { ...errors, ...(start && { start }), ...(empty.length ? Object.fromEntries(empty.map((v) => [`vars.${v.key}`, vars!])) : vars && { vars }) };
}

/** What a message can start from on this channel, and the template that is chosen. */
export function useSources(org: string, draft: Pick<Draft, 'channel' | 'start'>) {
  const options = useApi<ComposeOptions>(composePath(org));
  const catalogue = useApi<Catalogue>(draft.channel === 'whatsapp' ? cataloguePath(org, 'approved', '') : null);
  // Without it the message goes through the default connection, so nothing waits for it.
  const connections = useConnections(org);
  const choices = connections.data?.items.find((c) => c.slot === draft.channel)?.choices ?? [];
  const own = (options.data?.templates ?? []).filter((t) => t.channel === draft.channel);
  const approved = draft.channel === 'whatsapp' ? (catalogue.data?.items ?? []) : [];
  const ownPicked = own.find((t) => draft.start === `own:${t.id}`);
  const approvedPicked = approved.find((t) => draft.start === `approved:${t.id}`);
  return {
    error: options.error ?? catalogue.error,
    retry: options.error ? options.reload : catalogue.reload,
    ready: Boolean(options.data) && (draft.channel !== 'whatsapp' || Boolean(catalogue.data)),
    own,
    approved,
    ownPicked,
    approvedPicked,
    variables: ownPicked?.variables ?? (approvedPicked?.variables ?? []).map((key) => ({ key, sample: '', description: '' })),
    fragments: options.data?.fragments ?? [],
    choices,
  };
}
type Picked = Readonly<{ ownPicked?: TemplateOffer; approvedPicked?: ProviderTemplate }>;

const needsMedia = (channel: Channel, { ownPicked, approvedPicked }: Picked) =>
  channel === 'whatsapp' && ['image', 'video', 'document'].includes((ownPicked ?? approvedPicked)?.header ?? '');

/** The message as the server takes it. */
export function bodyOf(draft: Draft, picked: Picked): ComposeBody {
  const { channel, vars, files } = draft;
  const { ownPicked, approvedPicked } = picked;
  const typed = !ownPicked && !approvedPicked;
  const email = channel === 'email';
  return {
    channel,
    to: draft.to,
    ...(!approvedPicked && draft.connection && { connection: draft.connection }),
    sendAt: draft.sendAt && new Date(draft.sendAt).toISOString(),
    ...(ownPicked && { template: ownPicked.id }),
    ...(approvedPicked && { approved: approvedPicked.id }),
    ...(typed ? { body: draft.body, category: draft.category } : { vars }),
    ...(typed && email && { subject: draft.subject, fragment: draft.fragment }),
    ...(email && { cc: draft.cc, bcc: draft.bcc, replyTo: draft.replyTo, files }),
    ...(needsMedia(channel, picked) && { mediaUrl: draft.mediaUrl }),
  };
}

type Props = Readonly<{
  /** Its values hold those of `messageSchema`. */
  form: AnyForm;
  sources: ReturnType<typeof useSources>;
  /** Stands under the channel: who gets it. */
  children?: ReactNode;
  /** It goes to people by name, so others can get a copy. */
  copies?: boolean;
  /** The address of the own mailbox of who writes, when an email can go from it. */
  mine?: string;
  /** What may stand in the texts and values, said under them. */
  hint?: string;
}>;

export function MessageFields({ form, sources, children, copies, mine, hint = '' }: Props) {
  const { definition } = usePortal();
  const [channel, start]: [Channel, string] = form.watch(['channel', 'start']);
  const { own, approved, ownPicked, approvedPicked, variables } = sources;
  const picked = ownPicked ?? approvedPicked;
  const typed = !picked;
  const email = channel === 'email';
  const gone = !picked && start !== TYPED;
  const goneText = start.startsWith('approved:') ? 'That template is not approved any more. Choose another.' : 'That template is not in use any more. Choose another.';

  /** What was wrong before says nothing about another channel or template. */
  const pick = (next: Partial<Draft>) => {
    for (const [name, value] of Object.entries({ vars: {}, ...next })) form.setValue(name, value);
    form.clearErrors();
  };
  const filesField = definition.modules.find((m) => m.id === 'messages')!.fields.find((f) => f.key === 'files')!;
  const textHelp = [email && 'Plain lines become paragraphs; HTML stays as it is.', hint].filter(Boolean).join(' ');

  return (
    <>
      <ToggleButtonGroup size="small" exclusive value={channel} onChange={(_, v: Channel | null) => v && pick({ channel: v, start: TYPED, connection: '' })} aria-label="Send by">
        {CHANNELS.map(([id, label]) => <ToggleButton key={id} value={id}>{label}</ToggleButton>)}
      </ToggleButtonGroup>
      {children}
      {!approvedPicked && (sources.choices.length > 1 || mine) && (
        <FormSelect
          size="small" name="connection" label="Send through" none="The default connection"
          options={[
            ...(mine ? [{ value: 'mine', label: `My mailbox (${mine})` }] : []),
            ...sources.choices.map((c) => ({ value: c.id, label: [c.name, c.provider !== c.name && c.provider, c.isDefault && 'default'].filter(Boolean).join(', ') })),
          ]}
        />
      )}
      <FormField<string> name="start">
        {({ error, onChange: _, value, ...input }) => (
          <TextField
            {...input} select size="small" label="Start from" value={picked ? value : TYPED} onChange={(e) => pick({ start: e.target.value })}
            error={Boolean(error)} helperText={error ?? (gone ? goneText : '')}
          >
            <MenuItem value={TYPED}>A text typed here</MenuItem>
            {approved.map((t) => <MenuItem key={t.id} value={`approved:${t.id}`}>{t.name} ({t.language}, approved)</MenuItem>)}
            {own.map((t) => <MenuItem key={t.id} value={`own:${t.id}`}>{t.name}</MenuItem>)}
          </TextField>
        )}
      </FormField>
      {typed && (
        <>
          {email && <FormText size="small" name="subject" label="Subject" />}
          <FormText size="small" name="body" label="Text" hint={textHelp} multiline minRows={5} maxRows={16} />
          <FormSelect size="small" name="category" label="Kind of message" hint="People who switched this kind off do not get it." options={CATEGORIES.map((value) => ({ value, label: categoryLabel(value) }))} />
          {email && <FormSelect size="small" name="fragment" label="Header and footer" none="None" options={sources.fragments.map((f) => ({ value: f.id, label: f.name }))} />}
        </>
      )}
      {variables.length > 0 && (
        <Stack spacing={1.5} role="group" aria-label="Values">
          {variables.map((v) => <FormText key={v.key} size="small" name={`vars.${v.key}`} label={`Value of ${v.key}`} hint={v.description || (v.sample && `For example ${v.sample}`)} />)}
          {hint && <FormHelperText>{hint} A value left empty takes the column with its name.</FormHelperText>}
        </Stack>
      )}
      {needsMedia(channel, sources) && <FormText size="small" name="mediaUrl" label={`Address of the ${picked!.header}`} hint="A public address that starts with https://" />}
      {email && (
        <>
          {copies && <FormText size="small" name="cc" label="Copy to (optional)" hint="Only for an email to one person." />}
          {copies && <FormText size="small" name="bcc" label="Hidden copy to (optional)" />}
          <FormText size="small" name="replyTo" label="Answers go to (optional)" hint="Leave it empty to use the address it is sent from." />
          <FormRecordInput field={filesField} module="messages" />
        </>
      )}
    </>
  );
}

/** What a person sees of the message. */
export function Preview({ channel, look }: Readonly<{ channel: string; look: EmailLook | ChatLook }>) {
  if (channel === 'email') {
    const { subject, html } = look as EmailLook;
    return (
      <Box>
        <Typography variant="body2" sx={{ fontWeight: 600, mb: 1, overflowWrap: 'anywhere' }}>Subject: {subject}</Typography>
        <HtmlPreview html={html} title="Email preview" height={420} />
      </Box>
    );
  }
  const chat = look as ChatLook;
  return <WhatsappBubble body={chat.text} header={{ kind: chat.header || 'none', text: chat.headerText, url: chat.mediaUrl }} footer={chat.footer} buttons={chat.buttons} />;
}
