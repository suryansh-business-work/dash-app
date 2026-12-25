/** What a stress test may do: the workflow of the CI, the one staging host it may load, and the most users and seconds. */
import { Card, Form, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import type { ReactNode } from 'react';
import type { StressSettingsData } from './api.ts';
import { grid, projectOptions, useProjects } from './common.tsx';
import { SavedPage } from './Platform.tsx';
import { stressSettingsSchema } from './schemas.ts';

function StressForm({ saved, save, banner, footer }: Readonly<{
  saved: { settings: StressSettingsData }; save: (settings: StressSettingsData) => Promise<void>; banner: ReactNode; footer: ReactNode;
}>) {
  const projects = useProjects();
  const form = useSchemaForm(stressSettingsSchema, { defaultValues: saved.settings, onSubmit: save });
  return (
    <Form form={form} label="Stress test settings" spacing={1.5}>
      {banner}
      <Card title="Switch">
        <FormSwitch name="enabled" label="Allow stress tests" />
      </Card>
      <Card title="The workflow in your CI">
        <Box sx={grid}>
          <FormSelect name="project" label="Project" none="Not chosen" options={projectOptions(projects.data?.items ?? [])} hint="The project whose CI token carries the runner's reports." />
          <FormText name="repo" label="Repository" placeholder="owner/name" />
          <FormText name="workflow" label="Workflow file" placeholder="stress.yml" hint="It must take the inputs dispatch_id, scenario, users, duration_seconds, ramp_seconds and target." />
          <FormText name="ref" label="Branch or tag" />
        </Box>
      </Card>
      <Card title="Limits">
        <Box sx={grid}>
          <FormText name="allowedHost" label="Staging host" placeholder="staging.example.com" hint="The only host that may be loaded, with the hosts below it. It needs a label called staging." />
          <FormNumber name="maxUsers" label="Most users at once" />
          <FormNumber name="maxDurationSeconds" label="Longest run (seconds)" />
          <FormNumber name="abortErrorPercent" label="Stop when this many percent fail" hint="0 never stops a run by itself." />
          <FormNumber name="stopServerPercent" label="Stop when the server is this full (percent)" hint="Processor or memory, in two reports after each other. 0 never stops a run." />
        </Box>
      </Card>
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}><FormSubmit />{footer}</Stack>
    </Form>
  );
}

export function StressSettings({ title }: Readonly<{ title: string }>) {
  return (
    <SavedPage<StressSettingsData> title={title} description="Where stress tests may run, and how hard." path="stress/settings">
      {(parts) => <StressForm {...parts} />}
    </SavedPage>
  );
}
