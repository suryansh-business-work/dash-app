/** The guard against prompt injection: what happens to values that try to take over the AI app's model. */
import { ApiError, canManage, Card, Form, formatDateTime, FormRadio, FormSubmit, Loading, notifySuccess, notifyWarning, Problem, t, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, saveGuard, type Guard as Saved } from './api.ts';

const GUARD = y.object({ mode: y.string().oneOf(['block', 'warn', 'off'] as const).defined() });

function GuardForm({ saved, onSaved }: Readonly<{ saved: Saved; onSaved: (next: Saved) => void }>) {
  const { org, session } = usePortal();
  const fixed = !canManage(session, org);
  const form = useSchemaForm(GUARD, {
    defaultValues: { mode: saved.mode },
    onSubmit: async ({ mode }) => {
      try {
        onSaved(await saveGuard(org.slug, { mode, version: saved.version }));
        notifySuccess(t('Saved.'));
      } catch (e) {
        const current = e instanceof ApiError && e.status === 409 ? (e.body as { current: Saved }).current : undefined;
        if (!current) throw e;
        onSaved(current);
        notifyWarning(t('Someone else changed the guard. This is the latest: make your change again.'));
      }
    },
  });
  return (
    <Form form={form} label={t('Guard against prompt injection')}>
      <FormRadio
        name="mode" label={t('When values try to take over the AI app')} disabled={fixed}
        options={[
          { value: 'block', label: t('Refuse them') },
          { value: 'warn', label: t('Let them through and warn the AI app') },
          { value: 'off', label: t('Do not check') },
        ]}
      />
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
        {!fixed && <FormSubmit>{t('Save guard')}</FormSubmit>}
        {saved.savedBy && saved.savedAt && <Typography variant="caption" color="text.secondary">{t('Last changed by {{person}}, {{when}}.', { person: saved.savedBy, when: formatDateTime(saved.savedAt) })}</Typography>}
      </Stack>
    </Form>
  );
}

export function Guard() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Saved>(api(org.slug, 'guard'));
  const [newest, setNewest] = useState<Saved | null>(null);
  const saved = newest ?? data;
  return (
    <Card title={t('Guard against prompt injection')}>
      <Stack spacing={2}>
        <Typography variant="body2" color="text.secondary">
          {t('Text that people wrote, such as a lead\'s note or a customer\'s mail, can try to give the AI app orders. The one connector for every portal checks the values an AI app sends and the answers it gets: phrases like "ignore all previous instructions" are refused or flagged, and invisible characters are removed from answers.')}
        </Typography>
        {error ? <Problem error={error} retry={reload} /> : !saved ? <Loading /> : <GuardForm key={saved.version} saved={saved} onSaved={setNewest} />}
      </Stack>
    </Card>
  );
}
