/** Making or changing a campaign: what it is, who gets it, the message, and when it goes. */
import {
  CodeEditor, formatDateTime, FormAutocomplete, FormDateTime, FormField, FormSelect, FormText, HtmlPreview, KeyValues, listQuery, moduleApi, recordApi, RichTextEditor, SectionHeader,
  useApi, usePortal, useSchemaForm, withQuery, Wizard, type PortalRecord,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef } from 'react';
import { createRecord, num, str, updateRecord, type Page } from '../api.ts';
import { instant, Loading, localInput, plural, Problem } from '../common.tsx';
import { campaignSchema } from '../schemas.ts';
import { ButtonLinks, TemplateField } from '../WhatsApp.tsx';
import { EmailBlocks } from './EmailBlocks.tsx';
import { ownFieldsPath, readDesign, type OwnFields } from './email.ts';
import { mailRulesPath, type MailRulesValue } from './MailRules.tsx';
import { WriteEmail } from './WriteEmail.tsx';
import { peoplePath, saveHand, sends, type AudienceCheck, type Hand } from './api.ts';

/** The contact's values a message can use, as `{{field|text when empty}}`. */
export const FIELDS: ReadonlyArray<[string, string]> = [
  ['first_name', 'First name'], ['name', 'Full name'], ['last_name', 'Last name'], ['company', 'Company'], ['city', 'City'],
  ['email', 'Email'], ['phone', 'Phone'], ['handle', 'Social handle'], ['organization', 'Your organization'],
];
const FORMATS = [['text', 'Plain text'], ['rich', 'Formatted text'], ['blocks', 'Blocks, in your look'], ['html', 'HTML']] as const;
const NOBODY: Hand = { exclude: [], include: [], leaveOut: [] };

export function CampaignWizard({ id, onCancel, onDone }: Readonly<{ id: string; onCancel: () => void; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const campaign = useApi<PortalRecord>(id ? recordApi(org.slug, 'campaigns', id) : null);
  const people = useApi<AudienceCheck>(id ? peoplePath(org.slug, id, 'left-out', '', 1) : null);
  const lists = useApi<Page>(withQuery(moduleApi(org.slug, 'audiences'), listQuery({ pageSize: 100, sort: { field: 'name', dir: 'asc' } })));
  const error = campaign.error ?? people.error ?? lists.error;
  if (error) return <Problem error={error} retry={() => { campaign.reload(); people.reload(); lists.reload(); }} />;
  if (!lists.data || (id && (!campaign.data || !people.data))) return <Loading />;
  return <Form campaign={campaign.data} hand={people.data?.hand ?? NOBODY} lists={lists.data.items} onCancel={onCancel} onDone={onDone} />;
}

type FormProps = Readonly<{ campaign: PortalRecord | null; hand: Hand; lists: PortalRecord[]; onCancel: () => void; onDone: (id: string) => void }>;

function Form({ campaign, hand, lists, onCancel, onDone }: FormProps) {
  const { org } = usePortal();
  const kinds = useApi<MailRulesValue>(mailRulesPath(org.slug)).data?.kinds ?? [];
  const v = campaign?.values ?? {};
  const record = useRef(campaign);
  const form = useSchemaForm(campaignSchema, {
    defaultValues: {
      name: str(v.name), goal: str(v.goal), channel: sends(v.channel) ? str(v.channel) : 'email', audience: str(v.audience), exclude: hand.exclude, kind: hand.kind ?? '', subject: str(v.subject),
      preheader: str(v.preheader), bodyMode: str(v.bodyMode) || 'text', body: str(v.body), template: str(v.template), params: str(v.params), mediaUrl: str(v.mediaUrl), buttonLinks: str(v.buttonLinks),
      scheduledAt: localInput(str(v.scheduledAt)), ...readDesign(str(v.design)),
    },
    onSubmit: async ({ exclude, kind, blocks, noLogo, ...c }) => {
      const mail = c.channel === 'email';
      const made = mail && c.bodyMode === 'blocks';
      const values = {
        ...c, subject: mail ? c.subject : null, preheader: mail ? c.preheader : null, bodyMode: mail ? c.bodyMode : null, body: mail && !made ? c.body : null, design: made ? JSON.stringify({ noLogo, blocks }) : null,
        template: mail ? null : c.template, params: mail ? null : c.params, mediaUrl: (!mail && c.mediaUrl) || null, buttonLinks: (!mail && c.buttonLinks) || null, scheduledAt: instant(String(c.scheduledAt)) || null,
      };
      // A second try, after the excluded lists failed to save, changes the campaign the first try made.
      const saved = record.current ? await updateRecord(org.slug, 'campaigns', record.current, values) : await createRecord(org.slug, 'campaigns', { ...values, status: 'planned' });
      record.current = saved;
      const kept = mail ? kind : '';
      const handChanged = exclude.join() !== hand.exclude.join() || kept !== (hand.kind ?? '');
      await (handChanged && saveHand(org.slug, saved.id, { ...hand, exclude, kind: kept }));
      onDone(saved.id);
    },
  });
  const now = form.watch();
  const email = now.channel === 'email';
  const listName = (x: string) => str(lists.find((l) => l.id === x)?.values.name) || 'A deleted list';
  const add = (name: string, value: unknown) => form.setValue(name as never, value as never, { shouldDirty: true });
  /** In an email of blocks a personal field goes to the end of the last words. */
  const toBlocks = (field: string) => {
    const last = now.blocks.findLastIndex((b) => b.kind === 'text' || b.kind === 'beside');
    if (last >= 0) add(`blocks.${last}.text`, now.blocks[last]!.text + field);
  };
  const known = [...new Set([...lists.map((l) => l.id), ...hand.exclude])];

  const steps = [
    {
      label: 'Campaign',
      fields: ['name', 'goal', 'channel'],
      content: (
        <Stack spacing={2}>
          <FormText name="name" label="Name" />
          <FormSelect name="channel" label="Channel" hint={email ? undefined : 'WhatsApp lets a business start a chat only with a template it approved.'} options={[{ value: 'email', label: 'Email' }, { value: 'whatsapp', label: 'WhatsApp' }]} />
          <FormText name="goal" label="Goal (optional)" hint="What a good result looks like, for the people who read the report." />
        </Stack>
      ),
    },
    {
      label: 'Audience',
      fields: ['audience', 'exclude', 'kind'],
      content: (
        <Stack spacing={2}>
          {lists.length === 0 && <Alert severity="info">There are no audiences yet. Make one under Audiences first.</Alert>}
          <FormSelect
            name="audience"
            label="Goes to"
            hint="People without an address, and people who opted out, are left out by themselves."
            options={lists.map((l) => ({ value: l.id, label: `${str(l.values.name)} (${plural(num(l.values.memberCount) ?? 0, 'person', 'people')})` }))}
          />
          <FormAutocomplete name="exclude" multiple label="But not to anyone in (optional)" options={known.filter((x) => x !== now.audience).map((x) => ({ value: x, label: listName(x) }))} />
          {email && kinds.length > 0 && (
            <FormSelect name="kind" label="Kind of email" hint="People can leave one kind and still get the others." none="Marketing in general" options={kinds.map((k) => ({ value: k.key, label: k.label }))} />
          )}
        </Stack>
      ),
    },
    {
      label: 'Message',
      fields: ['subject', 'preheader', 'body', 'blocks', 'template', 'params', 'mediaUrl', 'buttonLinks'],
      content: email ? (
        <Stack spacing={2}>
          <WriteEmail
            campaign={now.name} goal={str(now.goal)} now={now.bodyMode === 'text' ? now.body : ''}
            onWritten={(w) => { add('bodyMode', 'text'); add('subject', w.subject); add('preheader', w.preheader); add('body', w.body); }}
          />
          <FormText name="subject" label="Subject" />
          <FormText name="preheader" label="Preview text (optional)" hint="The grey line after the subject in an inbox." />
          <FormSelect name="bodyMode" label="Format" sx={{ maxWidth: 240 }} options={FORMATS.map(([value, label]) => ({ value, label }))} />
          {now.bodyMode === 'text' && <FormText name="body" label="Message" multiline minRows={8} />}
          {now.bodyMode === 'rich' && <FormField<string> name="body">{({ value, onChange, error }) => <RichTextEditor label="Message" value={value} onChange={onChange} error={Boolean(error)} helperText={error} minHeight={220} />}</FormField>}
          {now.bodyMode === 'html' && (
            <>
              <FormField<string> name="body">{({ value, onChange, error }) => <CodeEditor label="Message" language="html" value={value} onChange={onChange} error={Boolean(error)} helperText={error} />}</FormField>
              <HtmlPreview html={now.body} title="As written" height={320} />
            </>
          )}
          {now.bodyMode === 'blocks' && <EmailBlocks design={{ noLogo: now.noLogo, blocks: now.blocks }} set={add} />}
          <Personal onPick={(f) => (now.bodyMode === 'blocks' ? toBlocks(f) : add('body', now.bodyMode === 'rich' ? now.body.replace(/(<\/p>)?$/, (end) => f + end) : now.body + f))} />
        </Stack>
      ) : (
        <Stack spacing={2}>
          <FormField<string> name="template">
            {({ value, onChange, error }) => (
              <TemplateField label="Approved template" value={value} given={now.params.split('\n').filter((l) => l.trim()).length} onChange={onChange} error={error} helperText="Pick one, or type its name exactly as the WhatsApp provider shows it." />
            )}
          </FormField>
          <FormText name="params" label="Values for the template (optional)" hint="One a line, in the order of the template's placeholders." multiline minRows={4} />
          <Personal onPick={(f) => add('params', now.params + f)} />
          <FormField<string> name="buttonLinks">{({ value, onChange, error }) => <ButtonLinks template={now.template} value={value} onChange={onChange} error={error} />}</FormField>
          <FormText name="mediaUrl" label="Picture, video or document (optional)" hint="The https:// address of what the template starts with, if it starts with one." />
        </Stack>
      ),
    },
    {
      label: 'Time and review',
      fields: ['scheduledAt'],
      content: (
        <Stack spacing={2}>
          <FormDateTime name="scheduledAt" label="Send at (optional)" hint="Leave it empty to send as soon as it is launched." />
          <KeyValues
            items={[
              ['Campaign', now.name],
              ['Channel', email ? 'Email' : 'WhatsApp'],
              ['Goes to', listName(now.audience)],
              ['Not to', now.exclude.map(listName).join(', ') || null],
              [email ? 'Subject' : 'Template', email ? now.subject : now.template],
              ['Goes out', now.scheduledAt ? formatDateTime(instant(now.scheduledAt)) : 'When it is launched'],
            ]}
          />
          <Alert severity="info">Saving sends nothing. On the next page you see who it reaches and how it reads, send a test, and launch it.</Alert>
        </Stack>
      ),
    },
  ];

  return (
    <Stack spacing={2}>
      <SectionHeader title={campaign ? `Edit ${str(v.name)}` : 'New campaign'} />
      <Wizard steps={steps} submitLabel="Save campaign" form={form} onCancel={onCancel} />
    </Stack>
  );
}

function Personal({ onPick }: Readonly<{ onPick: (field: string) => void }>) {
  const { org } = usePortal();
  const own = useApi<OwnFields>(ownFieldsPath(org.slug));
  const all = [...FIELDS, ...(own.data?.items ?? []).map((f): [string, string] => [f.key, f.label])];
  return (
    <div>
      <Typography variant="body2" color="text.secondary">Add something personal at the end. Text after | is used when it is empty: {'{{first_name|there}}'}.</Typography>
      {all.map(([key, label]) => <Button key={key} size="small" onClick={() => onPick(`{{${key}}}`)}>{label}</Button>)}
    </div>
  );
}
