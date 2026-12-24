/** The installers of the desktop app on this server: how much room each version takes, and how many versions stay. */
import { Card, Form, FormSubmit, FormSwitch, FormText, notifySuccess, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { saveSettings } from './api.ts';
import { byteText, Empty, Loaded, Rows, Stats } from './common.tsx';
import { installerSettingsSchema } from './schemas.ts';
import { ask, toolPath, type InstallerRule, type Installers, type Ready } from './serverTools.ts';
import { at, ToolPage, WhyDialog } from './ServerTools.tsx';

const ABOUT = 'Installers take hundreds of megabytes a version. The newest versions keep their files; an older one keeps its place in the list with a note of when its files went.';

export function AppBuilds({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <ToolPage title={title} description={ABOUT}>
      {(now, reload) => (
        <>
          <Loaded<Installers> path={toolPath(org.slug, 'installers')}>
            {(d, again) => (d.configured ? <Versions now={now} data={d} reload={again} /> : <Empty>No folder of installers is set up on this server.</Empty>)}
          </Loaded>
          <RuleForm initial={now.installerRule} onSaved={reload} />
        </>
      )}
    </ToolPage>
  );
}

function Versions({ now, data, reload }: Readonly<{ now: Ready; data: Installers; reload: () => void }>) {
  const { org } = usePortal();
  const [asking, setAsking] = useState(false);
  const { keep } = now.installerRule;
  const whole = data.versions.filter((v) => v.files > 0);
  return (
    <>
      <Stats items={[['Versions with files', whole.length], ['Room they take', byteText(whole.reduce((n, v) => n + v.bytes, 0))], ['Loose files', data.stray, 'They belong to no version']]} />
      <Card title="Versions" action={<Button variant="outlined" color="inherit" disabled={now.locked || (whole.length <= keep && data.stray === 0)} onClick={() => setAsking(true)}>Remove old ones now</Button>}>
        <Rows
          label="Versions" head={['Version', 'Built', 'Files', 'Size']} empty="No version was built yet."
          rows={data.versions.map((v) => ({
            key: v.version,
            cells: [
              v.version, at(v.at || v.removed?.at || 0),
              v.removed ? <Typography key="r" variant="body2" color="text.secondary">Removed {at(v.removed.at)} by {v.removed.by}</Typography> : v.files,
              byteText(v.removed ? v.removed.bytes : v.bytes),
            ],
          }))}
        />
      </Card>
      {asking && (
        <WhyDialog
          title="Remove old installers?" danger submitLabel="Remove" done="Old installers are removed."
          description={`The newest ${keep} versions keep their files, and so does everything from the last day.`}
          run={(reason) => ask(org.slug, 'installers/tidy', { keep, reason })} onClose={() => setAsking(false)} onDone={() => { setAsking(false); reload(); }}
        />
      )}
    </>
  );
}

function RuleForm({ initial, onSaved }: Readonly<{ initial: InstallerRule; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(installerSettingsSchema, {
    defaultValues: initial,
    onSubmit: async (rule) => {
      await saveSettings(org.slug, 'installers', rule);
      notifySuccess('Saved.');
      onSaved();
    },
  });
  return (
    <Card title="How many stay">
      <Form form={form}>
        <Stack spacing={2}>
          <FormText name="keep" label="Versions that keep their files" hint="From 1 to 20. The build itself never leaves more than five." />
          <FormSwitch name="auto" label="Remove older ones by themselves" />
          <div><FormSubmit>Save</FormSubmit></div>
        </Stack>
      </Form>
    </Card>
  );
}
