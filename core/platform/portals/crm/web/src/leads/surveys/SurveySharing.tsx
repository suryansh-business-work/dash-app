/**
 * Sharing a survey with everybody: without a name or only with a proven email address, the thank-you text, the link to
 * copy (with a source, to see where people came from) and stopping it. Owners and admins change it.
 */
import { Card, errorMessage, Form, FormDate, FormNumber, FormRadio, FormSubmit, FormText, notifyError, notifySuccess, useConfirm, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { surveyShareSchema } from '../../schemas.ts';
import type { Survey } from '../detail/tabsApi.ts';
import { shareSurvey, stopSurvey } from './openApi.ts';

/** The link with a word that says where it is posted. */
export function withSource(url: string, source: string): string {
  const clean = source.trim();
  return clean ? `${url}?source=${encodeURIComponent(clean)}` : url;
}

function LinkCard({ url, mayStop, onStop }: Readonly<{ url: string; mayStop: boolean; onStop: () => void }>) {
  const [source, setSource] = useState('');
  const link = withSource(url, source);
  const copy = () => navigator.clipboard.writeText(link).then(() => notifySuccess('Link copied.'), () => notifyError('Select the link and copy it by hand.'));
  return (
    <Card title="The link">
      <Stack spacing={2}>
        <TextField label="Where you post it (optional)" value={source} onChange={(e) => setSource(e.target.value)} helperText="A word such as newsletter or counter: the results show how many came from there." slotProps={{ htmlInput: { maxLength: 60 } }} />
        <TextField label="Link" value={link} slotProps={{ htmlInput: { readOnly: true } }} onFocus={(e) => e.target.select()} />
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
          <Button variant="contained" color="inherit" onClick={() => void copy()}>Copy link</Button>
          <Button color="inherit" component="a" href={url} target="_blank" rel="noopener">Open it</Button>
          {mayStop && <Button color="error" onClick={onStop}>Stop the link</Button>}
        </Stack>
      </Stack>
    </Card>
  );
}

export function SurveySharing({ survey, onChanged }: Readonly<{ survey: Survey; onChanged: () => void }>) {
  const { org, session } = usePortal();
  const confirm = useConfirm();
  const manager = session.user.admin || org.role === 'owner' || org.role === 'admin';
  const share = survey.share;
  const live = share?.state === 'live';
  const form = useSchemaForm(surveyShareSchema, {
    defaultValues: { mode: share?.mode ?? 'anonymous', thanks: share?.thanks ?? '', closesOn: share?.closesOn ?? '', maxAnswers: share?.maxAnswers ?? null },
    onSubmit: async (values) => {
      await shareSurvey(org.slug, survey.id, values);
      notifySuccess(live ? 'Saved.' : 'The survey is live. Copy its link.');
      onChanged();
    },
  });
  const stop = async () => {
    if (!(await confirm({ title: 'Stop the link?', message: 'Nobody can open it any more. The responses stay. Sharing the survey again makes a new link.', confirmLabel: 'Stop the link', destructive: true }))) return;
    try {
      await stopSurvey(org.slug, survey.id);
      notifySuccess('The link is stopped.');
      onChanged();
    } catch (e) { notifyError(errorMessage(e)); }
  };
  return (
    <Stack spacing={2} sx={{ maxWidth: 720 }}>
      {!survey.active && <Alert severity="warning">This survey is off, so its link is closed. Switch it on in Lead surveys.</Alert>}
      {share?.url && <LinkCard url={share.url} mayStop={manager} onStop={() => void stop()} />}
      {!live && <Typography variant="body2" color="text.secondary">{share?.state === 'closed' ? 'The link was stopped.' : 'This survey is not shared yet.'} A shared survey has one link that anybody can open and answer.</Typography>}
      {manager ? (
        <Card title="How people answer">
          <Form form={form} label="How people answer">
            <FormRadio name="mode" label="Names" options={[
              { value: 'anonymous', label: 'Without a name: we do not ask who it is' },
              { value: 'verified', label: 'With an email address, proven by a code. They get a copy, and the answers show on the lead with that address' },
            ]} />
            <FormText name="thanks" label="Thank-you text (optional)" multiline minRows={2} />
            <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
              <FormDate name="closesOn" label="Last day to answer (optional)" />
              <FormNumber name="maxAnswers" label="Close after this many answers (optional)" />
            </Stack>
            <div><FormSubmit>{live ? 'Save' : 'Share the survey'}</FormSubmit></div>
          </Form>
        </Card>
      ) : <Alert severity="info">Only owners and admins can share a survey or stop its link.</Alert>}
    </Stack>
  );
}
