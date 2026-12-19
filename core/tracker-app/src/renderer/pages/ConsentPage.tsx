import { yupResolver } from '@hookform/resolvers/yup';
import { Box, Button, Paper, Stack, Typography } from '@mui/material';
import { useForm } from 'react-hook-form';
import type { ConsentReply, ConsentText } from '../../shared/api.ts';
import { forms } from '../../shared/commands.ts';
import { t } from '../../shared/texts.ts';
import { CallError, useAction, useApp, useCall } from '../bridge.tsx';
import { Field, useSubmit } from '../kit/form.tsx';
import { ErrorLine, Page, Section, Waiting } from '../kit/layout.tsx';
import { GatePage } from './GatePage.tsx';

/** The organization's words about what is recorded. Until the person agrees to them, nothing is. */
export function ConsentPage() {
  const { consent } = useApp();
  return <GatePage>{consent ? <Question consent={consent} /> : <Waiting />}</GatePage>;
}

function Question({ consent: { version, title, text, facts } }: Readonly<{ consent: ConsentText }>) {
  const call = useCall();
  const named = useApp().settings!.consentName;
  const declining = useAction();
  const form = useForm({ resolver: yupResolver(forms.consent(named)), mode: 'onTouched', defaultValues: { name: '' } });
  const answer = async (reply: ConsentReply, name: string) => {
    try {
      await call('consent.answer', { version, answer: reply, name });
    } catch (failure) {
      throw failure instanceof CallError && failure.code === 'consent-changed' ? new CallError({ ...failure, message: t('consent.changed') }) : failure;
    }
  };
  const { onSubmit, error, busy } = useSubmit(form, ({ name }) => {
    declining.clear();
    return answer('accept', name);
  });
  const waits = busy || declining.busy;
  return (
    <Page title={title} text={t('consent.lead')}>
      <Paper variant="outlined" sx={{ p: { xs: 2, sm: 3 } }}><Typography sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{text}</Typography></Paper>
      <Section title={t('consent.facts')}>
        <Box component="ul" sx={{ m: 0, pl: 2.5, display: 'grid', gap: 1 }}>{facts.map((fact) => <Typography component="li" key={fact.key}>{fact.text}</Typography>)}</Box>
      </Section>
      <Stack component="form" noValidate spacing={2.5} onSubmit={(event) => void onSubmit(event)}>
        {named && <Box sx={{ maxWidth: 420 }}><Field form={form} name="name" label={t('consent.name')} hint={t('consent.nameHint')} autoComplete="name" /></Box>}
        <ErrorLine text={declining.error ?? error} />
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1.5 }}>
          <Button type="submit" variant="contained" size="large" loading={busy} disabled={waits}>{t('consent.accept')}</Button>
          <Button size="large" loading={declining.busy} disabled={waits} onClick={() => void declining.run(() => answer('decline', ''))}>{t('consent.decline')}</Button>
        </Stack>
        <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('consent.declineHint')}</Typography>
      </Stack>
    </Page>
  );
}
