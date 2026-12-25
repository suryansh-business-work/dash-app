/** The consent text: what the person agrees to before anything is recorded. An organization writes its own words; the facts come from the settings in force. */
import { ApiError, errorMessage, Form, FormSubmit, FormText, hiddenText, msg, notifyError, notifySuccess, notifyWarning, RichTextView, rules, t, useConfirm, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import CheckCircle from '@mui/icons-material/CheckCircleOutlined';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { answerConsent, type ConsentText, type Tracked } from './api.ts';
import { moment } from './common.tsx';

/** Rich text, or the plain text of before there was an editor. */
const Words = ({ text }: Readonly<{ text: string }>) => text.trimStart().startsWith('<') ? <RichTextView html={text} /> : <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{text}</Typography>;

/** The text as people read it: the organization's words, its policy as Legal wrote it, and the facts. */
export function ConsentWords({ consent }: Readonly<{ consent: ConsentText }>) {
  const { own, policy } = consent;
  return (
    <Stack spacing={1.5}>
      <Typography variant="h3">{consent.title}</Typography>
      {own && <Words text={own} />}
      {policy && (
        <Box component="section" aria-label={policy.title} sx={{ borderLeft: 3, borderColor: 'divider', pl: 2, overflowWrap: 'anywhere' }}>
          <Typography variant="h3" component="h4" sx={{ mb: 1 }}>{policy.title}</Typography>
          <Words text={policy.content} />
        </Box>
      )}
      <Box component="ul" aria-label={t('What is recorded')} sx={{ m: 0, pl: 2.5, display: 'grid', gap: 0.75 }}>
        {consent.facts.map((f) => <Typography key={f.key} component="li" variant="body2">{f.text}</Typography>)}
      </Box>
    </Stack>
  );
}

const ANSWER = { asked: y.object({ name: rules.text(120).required(msg('Type your full name')).min(2, msg('Type your full name')) }), plain: y.object({ name: rules.text(120) }) };

/** The yes to the text: with the person's full name when the organization asks for it. */
function Accept({ consent, onAnswer }: Readonly<{ consent: Tracked['consent']; onAnswer: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(consent.nameRequired ? ANSWER.asked : ANSWER.plain, {
    defaultValues: { name: '' },
    onSubmit: async ({ name }) => {
      try {
        await answerConsent(org.slug, consent.version, true, name);
        notifySuccess(t('Thank you. The app may record your time now.'));
      } catch (e) {
        if (!(e instanceof ApiError) || e.status !== 409) throw e;
        notifyWarning(t('The text changed a moment ago. Read it again before you accept.'));
      }
      onAnswer();
    },
  });
  return (
    <Form form={form} label={t('Your answer')}>
      {consent.nameRequired && <FormText name="name" label={t('Your full name')} autoComplete="name" hint={t('It is kept with your consent.')} sx={{ maxWidth: 420 }} />}
      <Box><FormSubmit>{t('I accept')}<Box component="span" sx={hiddenText}> {t('what is recorded')}</Box></FormSubmit></Box>
    </Form>
  );
}

/** The text in force with the person's answer to it. */
export function MyConsent({ me, onAnswer }: Readonly<{ me: Tracked; onAnswer: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [busy, setBusy] = useState(false);
  const { consent } = me;

  const withdraw = async () => {
    const sure = await confirm({ title: t('Stop recording?'), message: t('A running session ends now, and the app records nothing until you accept again. Time that was recorded stays.'), confirmLabel: t('Withdraw consent'), destructive: true });
    if (!sure) return;
    setBusy(true);
    try {
      await answerConsent(org.slug, consent.version, false);
      notifySuccess(t('Recording stopped. Nothing more is recorded until you accept again.'));
      onAnswer();
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Stack spacing={2}>
      <ConsentWords consent={consent} />
      {consent.acceptedAt ? (
        <Stack direction="row" useFlexGap sx={{ gap: 1.5, alignItems: 'center', flexWrap: 'wrap' }}>
          <CheckCircle color="success" fontSize="small" /><Typography variant="body2">{t('You accepted this on {{when}}.', { when: moment(consent.acceptedAt) })}</Typography>
          <Button color="error" disabled={busy} onClick={() => void withdraw()}>{t('Withdraw consent')}</Button>
        </Stack>
      ) : (
        <>
          <Alert severity="warning">{t('Nothing is recorded before you accept this text.')}</Alert>
          {me.access.active && <Accept consent={consent} onAnswer={onAnswer} />}
        </>
      )}
    </Stack>
  );
}
