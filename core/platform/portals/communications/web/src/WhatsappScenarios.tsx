/**
 * WhatsApp scenarios: when something happens in another portal (an order ships, an invoice falls due), the person it
 * is about, or numbers of the team, get an approved template. Owners and admins choose and switch them.
 */
import {
  ApiError, canManage, Card, errorMessage, FormDialog, formatDateTime, FormRadio, FormSelect, FormSwitch, FormText, notifySuccess, SectionHeader, sectionPath, useApi, useConfirm,
  usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { count, Empty, Loading, Problem } from './common.tsx';
import { type Catalogue, cataloguePath, type ProviderTemplate } from './deskApi.ts';
import { ReadyScenarios } from './ReadyScenarios.tsx';
import { scenarioSchema } from './schemas.ts';
import { deleteScenario, type Happening, previewScenario, saveScenario, type Scenario, type ScenarioBody, type ScenarioLook, type Scenarios, scenariosPath } from './whatsappApi.ts';
import { WhatsappBubble } from './WhatsappBubble.tsx';

const MEDIA = ['image', 'video', 'document'];
const bodyOf = ({ name, event, enabled, template, vars, mediaUrl, audience, numbers }: ScenarioBody): ScenarioBody => ({ name, event, enabled, template, vars, mediaUrl, audience, numbers });

/** The server names the values as one; here it stands under each that is empty. */
const atValues = ({ vars, ...errors }: Record<string, string>, values: Record<string, string>, keys: string[]): Record<string, string> => {
  const empty = vars ? keys.filter((k) => !values[k]!.trim()) : [];
  return { ...errors, ...(empty.length ? Object.fromEntries(empty.map((k) => [`vars.${k}`, vars!])) : vars && { vars }) };
};

function Look({ look }: Readonly<{ look: ScenarioLook }>) {
  return (
    <Stack spacing={1} role="status">
      {look.warnings.map((w) => <Alert key={w} severity="warning">{w}</Alert>)}
      {look.preview && (
        <>
          <Typography variant="body2" color="text.secondary">With sample values:</Typography>
          <WhatsappBubble
            body={look.preview.text} footer={look.preview.footer} buttons={look.preview.buttons}
            header={{ kind: look.preview.header || 'none', text: look.preview.headerText, url: look.preview.mediaUrl }}
          />
        </>
      )}
    </Stack>
  );
}

type EditorProps = Readonly<{ was?: Scenario; picture: string; happenings: Happening[]; templates: ProviderTemplate[]; onClose: () => void; onSaved: (all: Scenarios) => void }>;

function Editor({ was, picture, happenings, templates, onClose, onSaved }: EditorProps) {
  const { org } = usePortal();
  const [look, setLook] = useState<{ of: string; look: ScenarioLook } | null>(null);
  const keysOf = (id: string) => templates.find((t) => t.id === id)?.variables ?? [];
  const form = useSchemaForm(scenarioSchema, {
    defaultValues: was ? bodyOf(was) : { name: '', event: '', enabled: true, template: '', vars: {}, mediaUrl: '', audience: 'person', numbers: '' },
    // The other button only looks.
    onSubmit: async (values, intent) => {
      const keys = keysOf(values.template);
      const body: ScenarioBody = { ...values, vars: Object.fromEntries(keys.map((k) => [k, values.vars[k] ?? ''])) };
      const place = (errors: Record<string, string>) => atValues(errors, body.vars, keys);
      try {
        if (intent === 'save') {
          const all = await saveScenario(org.slug, body, was);
          notifySuccess(body.enabled ? `"${body.name}" is sent from now on.` : `"${body.name}" is saved and switched off.`);
          onSaved(all);
          return;
        }
        const of = JSON.stringify(form.getValues());
        const seen = await previewScenario(org.slug, body);
        setLook({ of, look: seen });
        if (Object.keys(seen.errors).length) throw new ApiError(422, 'Not ready yet. What is wrong is written under the fields.', seen.errors);
      } catch (e) {
        throw e instanceof ApiError ? new ApiError(e.status, e.message, place(e.fields), e.body) : e;
      }
    },
  });
  const draft = form.watch();
  const happening = happenings.find((h) => h.id === draft.event);
  const known = happening?.vars ?? [];
  const picked = templates.find((t) => t.id === draft.template);
  const gone = draft.template !== '' && !picked;
  const add = (key: string, name: string) => {
    const field = `vars.${key}` as const;
    form.setValue(field, `${draft.vars[key] ?? ''}{{${name}}}`, { shouldDirty: true });
    form.clearErrors(field);
  };
  return (
    <FormDialog title={was ? 'Change scenario' : 'New scenario'} form={form} onClose={onClose} description="Each happening sends one message to a number, however often it is reported. Opt-outs and sending rules hold.">
      <FormText name="name" label="Name" required />
      <FormSelect name="event" label="When" required>
        {happenings.map((h) => <MenuItem key={h.id} value={h.id}>{h.group}: {h.label}</MenuItem>)}
      </FormSelect>
      <FormRadio
        name="audience" label="Who gets it" row
        hint={happening?.byEmail && draft.audience === 'person' ? 'It goes to the number Customers has for the email address. Nobody gets it when there is none.' : undefined}
        options={[{ value: 'person', label: 'The person it is about' }, { value: 'team', label: 'Numbers of the team' }]}
      />
      {draft.audience === 'team' && <FormText name="numbers" label="Numbers" required multiline hint="Up to 10, with their country code, separated by commas or lines." />}
      <FormSelect
        name="template" label="Approved template" required
        hint={gone ? 'The template chosen before is not approved any more. Choose another.' : templates.length === 0 && 'No template is approved yet. Write one under WhatsApp templates and send it for approval.'}
      >
        {gone && <MenuItem value={draft.template} disabled>{was!.templateName || 'No longer there'}</MenuItem>}
        {templates.map((t) => <MenuItem key={t.id} value={t.id}>{t.name} ({t.language}{t.connection && `, ${t.connection}`})</MenuItem>)}
      </FormSelect>
      {picked && MEDIA.includes(picked.header) && <FormText name="mediaUrl" label={`Address of the ${picked.header}`} required={!(picked.header === 'image' && picture)} hint={picked.header === 'image' && picture ? 'Empty shows the picture of the ready-made scenarios.' : 'A public address that starts with https://'} />}
      {picked && picked.variables.length > 0 && (
        <Stack spacing={1.5} role="group" aria-label="Values">
          <Typography variant="body2" color="text.secondary">
            {known.length ? 'Text, with what the event says where it belongs.' : 'Choose when it is sent to see what the event says.'}
          </Typography>
          {picked.variables.map((k) => (
            <Box key={k} sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '3fr 2fr' }, gap: 1, alignItems: 'start' }}>
              <FormText name={`vars.${k}`} label={`Value of ${k}`} size="small" />
              <TextField select size="small" label={`Add to ${k}`} value="" disabled={known.length === 0} onChange={(e) => add(k, e.target.value)}>
                {known.map((v) => <MenuItem key={v.key} value={v.key}>{v.label} ({v.sample})</MenuItem>)}
              </TextField>
            </Box>
          ))}
        </Stack>
      )}
      <FormSwitch name="enabled" label="Switched on" />
      <Button variant="outlined" onClick={() => void form.submit(undefined, 'continue')} disabled={form.busy} sx={{ alignSelf: 'flex-start' }}>Preview</Button>
      {look?.of === JSON.stringify(draft) && <Look look={look.look} />}
    </FormDialog>
  );
}

/** How the template of a ready-made one stands at WhatsApp. */
const standing = ({ status, note }: { status: string; note: string }) =>
  status === 'pending-approval' || status === 'approved'
    ? 'It switches itself on once WhatsApp approved its text.'
    : `WhatsApp did not approve its text${note && `: ${note}`}. Change it under WhatsApp templates and send it again.`;

const whom = (s: Scenario) => (s.audience === 'team' ? `to ${count(s.numbers.split(/[,;\n]+/).filter((n) => n.trim()).length)} of the team` : 'to the person it is about');

type RowProps = Readonly<{ scenario: Scenario; label: string; editable: boolean; onEdit: () => void; onSaved: (all: Scenarios) => void }>;

function Row({ scenario: s, label, editable, onEdit, onSaved }: RowProps) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const run = async (work: () => Promise<Scenarios>) => {
    setBusy(true);
    setProblem(null);
    try {
      onSaved(await work());
    } catch (e) {
      setProblem([errorMessage(e), ...(e instanceof ApiError ? Object.values(e.fields) : [])].join(' '));
    }
    setBusy(false);
  };
  const remove = async () => {
    if (await confirm({ title: `Delete ${s.name}?`, message: 'It sends nothing from now on. What it sent stays in the log.', destructive: true, confirmLabel: 'Delete' })) await run(() => deleteScenario(org.slug, s.id));
  };
  return (
    <Box component="li" sx={{ py: 1, borderTop: 1, borderColor: 'divider', '&:first-of-type': { borderTop: 0 } }}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
        <Box sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{s.name}</Typography>
          <Typography variant="body2" color="text.secondary">{label}: {s.templateName || 'no template yet'}, {whom(s)}</Typography>
          {s.waiting && <Typography variant="body2">{standing(s.waiting)}</Typography>}
          <Typography variant="caption" color="text.secondary" component="div">{s.sent ? `${count(s.sent)} written, the last ${formatDateTime(s.lastAt!)}` : 'Nothing sent yet'}</Typography>
        </Box>
        <Switch
          checked={s.enabled} disabled={!editable || busy || Boolean(s.waiting)} slotProps={{ input: { 'aria-label': `Send: ${s.name}` } }}
          onChange={(e) => { const enabled = e.target.checked; void run(() => saveScenario(org.slug, { ...bodyOf(s), enabled }, s)); }}
        />
      </Stack>
      {problem && <Alert severity="error" sx={{ my: 0.5 }}>{problem}</Alert>}
      {editable && (
        <Stack direction="row" sx={{ gap: 1 }}>
          <Button onClick={onEdit} disabled={busy} aria-label={`Change: ${s.name}`}>Change</Button>
          <Button color="error" onClick={() => void remove()} disabled={busy} aria-label={`Delete: ${s.name}`}>Delete</Button>
        </Stack>
      )}
    </Box>
  );
}

export function WhatsappScenarios({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const { data, error, reload } = useApi<Scenarios>(scenariosPath(org.slug));
  const approved = useApi<Catalogue>(cataloguePath(org.slug, 'approved', ''));
  const [saved, setSaved] = useState<Scenarios | null>(null);
  const [open, setOpen] = useState<Scenario | 'new' | null>(null);
  const [ready, setReady] = useState(false);
  const editable = canManage(session, org);
  const all = saved ?? data;
  const of = new Map(all?.happenings.map((h) => [h.id, h]));
  const groups = [...new Set(all?.happenings.map((h) => h.group))].map((g) => ({ name: g, items: all!.items.filter((s) => of.get(s.event)?.group === g) })).filter((g) => g.items.length);
  // Codes go out by themselves, with a code in them.
  const templates = (approved.data?.items ?? []).filter((t) => t.category !== 'authentication');
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="What happens in your other portals and is also sent on WhatsApp, once each time, with a template WhatsApp approved."
        actions={editable && (
          <>
            <Button variant="outlined" onClick={() => setReady(true)} disabled={!all}>Ready-made</Button>
            <Button variant="contained" onClick={() => setOpen('new')} disabled={!all || !approved.data}>New scenario</Button>
          </>
        )}
      />
      {!editable && <Alert severity="info">Only owners and admins of the organization can change these.</Alert>}
      <Typography variant="body2" color="text.secondary">
        Bookings sends its own WhatsApp texts about a booking; switch them off there if a scenario takes over. See the <Link component={RouterLink} to={sectionPath(org.slug, 'whatsapp-logs')}>WhatsApp logs</Link> for what went out.
      </Typography>
      {error && <Problem error={error} retry={reload} />}
      {approved.error && <Problem error={approved.error} retry={approved.reload} />}
      {!all && !error && <Loading />}
      {all && groups.length === 0 && <Empty>No scenarios yet.</Empty>}
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' }, gap: 2, alignItems: 'start' }}>
        {groups.map((g) => (
          <Card key={g.name} title={g.name}>
            <Box component="ul" aria-label={g.name} sx={{ listStyle: 'none', m: 0, p: 0 }}>
              {g.items.map((s) => <Row key={s.id} scenario={s} label={of.get(s.event)!.label} editable={editable && Boolean(approved.data)} onEdit={() => setOpen(s)} onSaved={setSaved} />)}
            </Box>
          </Card>
        ))}
      </Box>
      {ready && <ReadyScenarios all={all!} onClose={() => setReady(false)} onSaved={setSaved} />}
      {open && <Editor was={open === 'new' ? undefined : open} picture={all!.picture} happenings={all!.happenings} templates={templates} onClose={() => setOpen(null)} onSaved={(now) => { setSaved(now); setOpen(null); }} />}
    </Stack>
  );
}
