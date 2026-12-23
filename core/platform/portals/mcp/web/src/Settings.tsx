/** The organization's rules for AI apps. Everybody may read them; owners and admins change them. */
import {
  ApiError, canManage, Card, Form, formatDateTime, FormAutocomplete, FormField, FormNumber, FormRadio, FormSubmit, FormSwitch, Loading, msg, notifySuccess, notifyWarning, Problem,
  rules, SectionHeader, t, useApi, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import FormControl from '@mui/material/FormControl';
import FormControlLabel from '@mui/material/FormControlLabel';
import Radio from '@mui/material/Radio';
import RadioGroup from '@mui/material/RadioGroup';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { api, saveRules, type ConnectInfo, type Rules, type ToolList } from './api.ts';
import { Guard } from './Guard.tsx';
import { PortalTicks } from './parts.tsx';
import { Prices } from './Prices.tsx';
import { rowsOf } from './Tools.tsx';

const list = y.array(y.string().defined()).defined();
const RULES = y.object({
  enabled: y.boolean().defined(), readOnly: y.boolean().defined(), who: y.string().oneOf(['admins', 'everyone'] as const).defined(),
  perHour: rules.whole(10, 20_000, msg('Choose a number from 10 to 20000.')),
  portals: list.nullable(), blockedTools: list, trustedHosts: list, version: y.number().defined(),
});

function RulesForm({ saved, portals, tools, onSaved }: Readonly<{ saved: Rules; portals: ConnectInfo['portals']; tools: string[]; onSaved: (next: Rules) => void }>) {
  const { org, session } = usePortal();
  const fixed = !canManage(session, org);
  const form = useSchemaForm(RULES, {
    defaultValues: saved,
    onSubmit: async (body) => {
      try {
        onSaved(await saveRules(org.slug, body));
        notifySuccess(t('Saved. The portals follow the new rules within seconds.'));
      } catch (e) {
        const current = e instanceof ApiError && e.status === 409 ? (e.body as { current?: Rules }).current : undefined;
        if (!current) throw e;
        onSaved(current);
        notifyWarning(t('Someone else changed the rules. These are the latest: make your change again.'));
      }
    },
  });
  // A portal this person cannot open may be in the rules too: it stays there.
  const known = [...portals.map(({ id, name }) => ({ id, name })), ...(saved.portals ?? []).filter((id) => !portals.some((p) => p.id === id)).map((id) => ({ id, name: id }))];

  return (
    <Form form={form} label={t('Rules for AI apps')}>
      {fixed && <Alert severity="info">{t('Only the owners and admins of {{org}} change these rules.', { org: org.name })}</Alert>}
      <Card title={t('Use')}>
        <Stack spacing={1.5}>
          <FormSwitch name="enabled" label={t('AI apps may be used')} disabled={fixed} hint={t('Off stops every connected app and token at once. They work again when you turn this on.')} />
          <FormSwitch name="readOnly" label={t('Only read')} disabled={fixed} hint={t('No app can change anything, whatever a person allowed it.')} />
          <FormRadio
            name="who" label={t('Who may use AI apps')} disabled={fixed} hint={t('Each person still gets only what they may see and do in a portal themselves.')}
            options={[{ value: 'admins', label: t('Owners and admins') }, { value: 'everyone', label: t('Everybody in the organization') }]}
          />
          <FormNumber name="perHour" label={t('Calls per hour')} disabled={fixed} hint={t('For one person in one portal.')} sx={{ maxWidth: 260 }} slotProps={{ htmlInput: { min: 10, max: 20000 } }} />
        </Stack>
      </Card>
      <Card title={t('Portals')}>
        <FormField<string[] | null> name="portals">
          {({ value, onChange, error }) => (
            <>
              <FormControl disabled={fixed}>
                <RadioGroup aria-label={t('Portals')} value={value ? 'some' : 'all'} onChange={(_, v) => onChange(v === 'all' ? null : portals.map((p) => p.id))}>
                  <FormControlLabel value="all" control={<Radio size="small" />} label={t('Every portal, also new ones')} />
                  <FormControlLabel value="some" control={<Radio size="small" />} label={t('Only these')} />
                </RadioGroup>
              </FormControl>
              {value && <PortalTicks legend={t('AI apps may use')} portals={known} value={value} onChange={onChange} error={error} disabled={fixed} />}
            </>
          )}
        </FormField>
      </Card>
      <Card title={t('Limits')}>
        <Stack spacing={2} sx={{ pt: 0.5 }}>
          <FormAutocomplete
            name="blockedTools" label={t('Tools that are off')} multiple freeSolo disabled={fixed} options={tools.map((value) => ({ value, label: value }))}
            hint={t('Such as crm.delete_record, or *.delete_record for every portal. Press Enter after each.')}
          />
          <FormAutocomplete
            name="trustedHosts" label={t('AI apps that may connect')} multiple freeSolo disabled={fixed} options={['claude.ai', 'chatgpt.com', 'cursor', 'vscode.dev', 'localhost'].map((value) => ({ value, label: value }))}
            hint={t('The address an app signs in through, such as claude.ai, or localhost for apps on your own computer. Empty: any app a person allows.')}
          />
        </Stack>
      </Card>
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
        {!fixed && <FormSubmit />}
        <Typography variant="caption" color="text.secondary">
          {saved.savedBy && saved.savedAt ? t('Last changed by {{person}}, {{when}}.', { person: saved.savedBy, when: formatDateTime(saved.savedAt) }) : t('These are the rules every organization starts with.')}
        </Typography>
      </Stack>
    </Form>
  );
}

export function Settings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const loaded = useApi<Rules>(api(org.slug, 'settings'));
  const portals = useApi<ConnectInfo>(api(org.slug, 'connect'));
  const all = useApi<ToolList>(api(org.slug, 'tools')).data;
  const [newest, setNewest] = useState<Rules | null>(null);
  const tools = useMemo(() => (all ? rowsOf(all, []).filter((r) => r.tool.kind !== 'read').map((r) => r.key) : []), [all]);
  const saved = newest ?? loaded.data;
  const error = loaded.error ?? portals.error;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={t('What AI apps may do in {{org}}. These rules hold for every person, app and token.', { org: org.name })} />
      {error && <Problem error={error} retry={() => { loaded.reload(); portals.reload(); }} />}
      {!error && (!saved || !portals.data) && <Loading />}
      {saved && portals.data && <RulesForm key={`${saved.version}-${saved.savedAt}`} saved={saved} portals={portals.data.portals} tools={tools} onSaved={setNewest} />}
      <Guard />
      <Prices />
    </Stack>
  );
}
