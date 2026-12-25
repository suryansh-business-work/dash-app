import { Card, Form, FormSubmit, FormSwitch, FormText, notifySuccess, SectionHeader, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { monitoringPath, saveMonitoring, str, type MonitoringView } from './api.ts';
import { AdminsOnly, Loading, Problem, useIsAdmin } from './common.tsx';
import { monitoringSchema } from './schemas.ts';
import { NoticeWords } from './UploadNotice.tsx';

function valuesOf(v: MonitoringView) {
  const x = v.values;
  return {
    autoCheck: x.autoCheck === true,
    chipEnabled: x.chipEnabled !== false,
    chipLabel: str(x.chipLabel),
    dialogTitle: str(x.dialogTitle),
    dialogIntro: str(x.dialogIntro),
    dialogPoints: str(x.dialogPoints),
    dialogFootnote: str(x.dialogFootnote),
    dismissLabel: str(x.dismissLabel),
    scanModel: str(x.scanModel),
    imagePromptText: v.imagePromptText,
  };
}

/** What people see on upload screens, as they will see it. */
function Preview({ form }: Readonly<{ form: ReturnType<typeof valuesOf> }>) {
  const points = form.dialogPoints.split('\n').map((l) => l.trim()).filter(Boolean);
  return (
    <Stack spacing={1} aria-label="Preview" role="region">
      <Typography variant="caption" color="text.secondary">Preview</Typography>
      {form.chipEnabled ? <Chip label={form.chipLabel || 'AI checks uploads'} size="small" sx={{ alignSelf: 'flex-start' }} /> : <Typography variant="body2" color="text.secondary">The notice is hidden.</Typography>}
      <Paper variant="outlined" sx={{ p: 1.5 }}>
        <Typography variant="h2" component="h3" gutterBottom>{form.dialogTitle || 'How uploaded images are checked'}</Typography>
        <NoticeWords notice={{ intro: form.dialogIntro, points, footnote: form.dialogFootnote }} />
        <Button size="small" variant="contained" sx={{ mt: 1 }} tabIndex={-1}>{form.dismissLabel || 'Got it'}</Button>
      </Paper>
    </Stack>
  );
}

function NoticeForm({ view }: Readonly<{ view: MonitoringView }>) {
  const { org } = usePortal();
  const form = useSchemaForm(monitoringSchema, {
    defaultValues: valuesOf(view),
    onSubmit: async (values) => {
      form.reset(valuesOf(await saveMonitoring(org.slug, values)));
      notifySuccess('Monitoring settings saved.');
    },
  });
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(0, 1fr) 360px' }, gap: 2, alignItems: 'start' }}>
      <Card>
        <Form form={form} spacing={1.5}>
          <FormSwitch
            name="autoCheck" label="Check pictures as they are uploaded, in every portal"
            hint="Each picture is one AI call, under the allowance of who uploaded it. A doubtful one is held back until an owner or admin decides. Pictures only their owner sees are never checked."
          />
          <FormSwitch name="chipEnabled" label="Show the notice on upload screens" />
          <FormText name="chipLabel" label="Notice label" hint="Up to 80 characters." />
          <FormText name="dialogTitle" label="Title of the explanation" />
          <FormText name="dialogIntro" label="Introduction" multiline minRows={3} />
          <FormText name="dialogPoints" label="Points" hint="One per line, up to 12." multiline minRows={4} />
          <FormText name="dialogFootnote" label="Footnote" multiline minRows={2} />
          <FormText name="dismissLabel" label="Close button" />
          <FormText name="scanModel" label="Model" hint="The model the image check runs on." />
          <FormText
            name="imagePromptText" label="Image check prompt" multiline minRows={6}
            hint={'Kept in the prompt library as monitoring.image-check. It must ask for JSON: { "risk": "low" | "medium" | "high", "summary": "…" }.'}
          />
          <FormSubmit color="primary" sx={{ alignSelf: 'flex-start' }} />
        </Form>
      </Card>
      <Card><Preview form={form.watch()} /></Card>
    </Box>
  );
}

/** Upload monitoring: the notice people see about AI checks of their images, the model, and the prompt the check sends. */
export function MonitoringSettings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const admin = useIsAdmin();
  const { data, error, reload } = useApi<MonitoringView>(admin ? monitoringPath(org.slug) : null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The notice people see about AI checks of their uploads, when pictures are checked, and the prompt the check sends." />
      {!admin ? <AdminsOnly what="monitoring settings" /> : error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : <NoticeForm view={data} />}
    </Stack>
  );
}
