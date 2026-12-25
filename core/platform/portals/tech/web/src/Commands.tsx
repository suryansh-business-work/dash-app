/** Ready-made commands of the server: each is fixed, so nothing can be typed into it. */
import { Card, CodeBlock, notifyError, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Loaded, message, Rows } from './common.tsx';
import { ask, toolPath, type Command, type Output } from './serverTools.ts';
import { ToolPage, WhyDialog } from './ServerTools.tsx';

const ABOUT = 'What one would type on the server to see how it does, ready to press. Each command is fixed, and every run is written down with your name.';

export function Commands({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <ToolPage title={title} description={ABOUT}>
      {(now) => <Loaded<{ commands: Command[] }> path={toolPath(org.slug, 'commands')}>{({ commands }) => <List all={commands} locked={now.locked} />}</Loaded>}
    </ToolPage>
  );
}

function List({ all, locked }: Readonly<{ all: Command[]; locked: boolean }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState('');
  const [out, setOut] = useState<Output | null>(null);
  const [asked, setAsked] = useState<Command | null>(null);
  const run = async (c: Command, reason: string) => {
    setBusy(c.id);
    try {
      setOut(await ask<Output>(org.slug, `commands/${c.id}`, { reason }));
    } finally {
      setBusy('');
    }
  };
  const press = (c: Command) => (c.changes ? setAsked(c) : void run(c, '').catch((e: unknown) => notifyError(message(e))));
  return (
    <Stack spacing={2}>
      {out && (
        <Card title={out.ok ? 'What it said' : 'It did not work'} action={<Button color="inherit" onClick={() => setOut(null)}>Close</Button>}>
          <CodeBlock label={`${out.line} (${(out.ms / 1000).toFixed(1)} s)`} text={out.output || 'It said nothing.'} />
        </Card>
      )}
      <Card title="Commands">
        <Rows
          label="Commands" head={['Name', 'What it runs', 'Run']} empty="There is no command."
          rows={all.map((c) => ({
            key: c.id,
            cells: [
              <div key="n">{c.label}<Typography variant="caption" color="text.secondary" component="div">{c.about}</Typography></div>,
              <Typography key="l" variant="caption" sx={{ fontFamily: 'monospace', overflowWrap: 'anywhere' }}>{c.line}</Typography>,
              <Button key="r" size="small" variant="outlined" color={c.changes ? 'error' : 'inherit'} aria-label={`Run ${c.label}`} loading={busy === c.id} disabled={locked || busy !== ''} onClick={() => press(c)}>Run</Button>,
            ],
          }))}
        />
      </Card>
      {asked && (
        <WhyDialog title={`Run "${asked.label}"?`} description={asked.about} submitLabel="Run" danger done="The command has ended." run={(reason) => run(asked, reason)} onClose={() => setAsked(null)} onDone={() => setAsked(null)} />
      )}
    </Stack>
  );
}
