import { FormDialog, FormSwitch, FormText, ScrollBox, SectionHeader, errorMessage, notifySuccess, useApi, useConfirm, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import { Alert, Box, Button, Card, Chip, CircularProgress, MenuItem, Stack, Table, TableBody, TableCell, TableHead, TableRow, TextField, Typography } from '@mui/material';
import { useCallback, useEffect, useState } from 'react';
import { agentsPath, connectionsPath, runWork, setAgent } from './api.ts';
import { agentSchema, appSchema } from './schemas.ts';
import type { Agent, Connection, ConnectionList, VobizApp, VobizNumber } from './types.ts';

function AgentDialog({ org, agent, onClose, onDone }: Readonly<{ org: string; agent: Agent; onClose: () => void; onDone: () => void }>) {
  const form = useSchemaForm(agentSchema, {
    defaultValues: { enabled: agent.enabled, callerId: agent.callerId },
    onSubmit: async (v) => {
      await setAgent(org, agent.email, { enabled: v.enabled, callerId: v.callerId });
      notifySuccess('Saved.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Calling for ${agent.email}`} submitLabel="Save" busyLabel="Saving…" maxWidth="xs" onClose={onClose}>
      <FormSwitch name="enabled" label="May make and take calls" />
      <FormText name="callerId" label="Calls show this number" hint="With the country code, like +919876543210. Empty: the connection's own number." />
    </FormDialog>
  );
}

function AppDialog({ org, connection, app, onClose, onDone }: Readonly<{ org: string; connection: string; app: VobizApp | null; onClose: () => void; onDone: () => void }>) {
  const form = useSchemaForm(appSchema, {
    defaultValues: { name: app?.name ?? '', answerUrl: app?.answerUrl ?? '', hangupUrl: app?.hangupUrl ?? '', fallbackUrl: app?.fallbackUrl ?? '' },
    onSubmit: async (v) => {
      await runWork(org, connection, 'vobiz.app-save', { ...v, id: app?.id ?? '', method: app?.answerMethod ?? 'POST', confirm: true });
      notifySuccess('The application was saved.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={app ? `Change ${app.name}` : 'Add an application'} submitLabel="Save" busyLabel="Saving…" maxWidth="sm" onClose={onClose} description="An application tells Vobiz what to do when a call arrives: it asks the answer address.">
      <FormText name="name" label="Name" required hint="Letters, digits, - and _." />
      <FormText name="answerUrl" label="Answer address" required hint="https only." />
      <FormText name="hangupUrl" label="Hangup address" />
      <FormText name="fallbackUrl" label="Fallback address" />
    </FormDialog>
  );
}

type Vobiz = { apps: VobizApp[]; numbers: VobizNumber[] };

/** What Vobiz has: applications, and which application answers each number. */
function Numbers({ org, connection, manager }: Readonly<{ org: string; connection: string; manager: boolean }>) {
  const confirm = useConfirm();
  const [data, setData] = useState<Vobiz | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [app, setApp] = useState<{ app: VobizApp | null } | null>(null);
  const load = useCallback(async () => {
    try {
      const [apps, numbers] = await Promise.all([runWork<{ apps: VobizApp[] }>(org, connection, 'vobiz.apps'), runWork<{ numbers: VobizNumber[] }>(org, connection, 'vobiz.numbers')]);
      setData({ apps: apps.apps, numbers: numbers.numbers });
    } catch (err) {
      setError(errorMessage(err));
    }
  }, [org, connection]);
  useEffect(() => void load(), [load]);

  async function attach(n: VobizNumber, appId: string) {
    const target = data?.apps.find((a) => a.id === appId);
    const yes = await confirm({
      title: target ? `Send calls to ${n.number} to ${target.name}?` : `Stop answering ${n.number}?`,
      message: 'This changes how Vobiz handles the number right away.', confirmLabel: target ? 'Attach' : 'Detach', destructive: !target,
    });
    if (!yes) return;
    try {
      await (target ? runWork(org, connection, 'vobiz.attach', { number: n.number, appId, confirm: true }) : runWork(org, connection, 'vobiz.detach', { number: n.number, confirm: true }));
      await load();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  if (!data && !error) return <CircularProgress size={24} aria-label="Loading numbers" />;
  return (
    <Stack spacing={1.5}>
      {error && (
        <Alert severity="error" onClose={() => setError(null)}>
          {error}
        </Alert>
      )}
      {data && (
        <>
          <Stack direction="row" sx={{ alignItems: 'center', justifyContent: 'space-between' }}>
            <Typography variant="subtitle1" component="h2">
              Applications
            </Typography>
            {manager && <Button onClick={() => setApp({ app: null })}>Add an application</Button>}
          </Stack>
          {data.apps.length === 0 && <Typography color="text.secondary">No applications yet.</Typography>}
          {data.apps.map((a) => (
            <Card key={a.id} variant="outlined" sx={{ p: 1.5 }}>
              <Stack direction="row" sx={{ alignItems: 'center', justifyContent: 'space-between', gap: 1 }}>
                <Box sx={{ minWidth: 0 }}>
                  <Typography variant="subtitle2">{a.name}</Typography>
                  <Typography variant="body2" color="text.secondary" sx={{ wordBreak: 'break-all' }}>
                    {a.answerUrl} · {a.numbers.length === 0 ? 'no numbers' : a.numbers.join(', ')}
                  </Typography>
                </Box>
                {manager && <Button onClick={() => setApp({ app: a })}>{`Change ${a.name}`}</Button>}
              </Stack>
            </Card>
          ))}
          <Typography variant="subtitle1" component="h2">
            Numbers
          </Typography>
          {data.numbers.length === 0 && <Typography color="text.secondary">This account has no numbers.</Typography>}
          {data.numbers.map((n) => (
            <Stack key={n.number} direction="row" sx={{ alignItems: 'center', justifyContent: 'space-between', gap: 1, flexWrap: 'wrap' }}>
              <Typography>{n.number}</Typography>
              <TextField select size="small" label={`Answered by ${n.number}`} value={n.appId ?? ''} disabled={!manager} onChange={(e) => void attach(n, e.target.value)} sx={{ minWidth: 240 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
                <MenuItem value="">Nothing</MenuItem>
                {data.apps.map((a) => (
                  <MenuItem key={a.id} value={a.id}>
                    {a.name}
                  </MenuItem>
                ))}
              </TextField>
            </Stack>
          ))}
        </>
      )}
      {app && (
        <AppDialog
          key={app.app?.id ?? 'new'} org={org} connection={connection} app={app.app} onClose={() => setApp(null)}
          onDone={() => {
            setApp(null);
            void load();
          }}
        />
      )}
    </Stack>
  );
}

/** The Vobiz application calls from the browser go through: made here, with the right answer address. */
function BrowserCalls({ org, connection, manager, onDone }: Readonly<{ org: string; connection: Connection; manager: boolean; onDone: () => void }>) {
  const confirm = useConfirm();
  const [error, setError] = useState<string | null>(null);
  const ready = Boolean(connection.config.browser_app);

  async function setUp() {
    const yes = await confirm({
      title: 'Set up calls from the browser?', confirmLabel: 'Set up',
      message: 'This saves the application “dashapp-browser” in your Vobiz account. Calls people make from their browser go through it; your numbers stay as they are.',
    });
    if (!yes) return;
    setError(null);
    try {
      await runWork(org, connection.id, 'vobiz.browser-setup', { confirm: true });
      notifySuccess('Calls from the browser are set up.');
      onDone();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <Stack spacing={1}>
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <Typography variant="subtitle1" component="h2">Calls from the browser</Typography>
        <Chip size="small" label={ready ? 'Set up' : 'Not set up'} color={ready ? 'success' : 'default'} />
        {manager && <Button onClick={() => void setUp()}>{ready ? 'Set up again' : 'Set up browser calls'}</Button>}
      </Stack>
      <Typography variant="body2" color="text.secondary">Everybody who may call can then talk from this computer in the CRM, without their phone ringing first.</Typography>
      {error && <Alert severity="error" onClose={() => setError(null)}>{error}</Alert>}
    </Stack>
  );
}

const state = (a: Agent) => {
  if (!a.enabled) return { label: 'Off', color: 'default' as const };
  const live = a.clients.filter((c) => c.registered);
  if (live.length > 0) return { label: `Signed in (${live.map((c) => c.platform).join(', ')})`, color: 'success' as const };
  const failed = a.clients.find((c) => c.error);
  return failed ? { label: `Problem: ${failed.error}`, color: 'warning' as const } : { label: 'Not signed in', color: 'default' as const };
};

/** Who may call, from which number, and whether their apps are signed in; and the Vobiz applications and numbers. */
export function CallingPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const list = useApi<ConnectionList>(connectionsPath(org.slug));
  const agents = useApi<{ agents: Agent[] }>(agentsPath(org.slug));
  const [open, setOpen] = useState<Agent | null>(null);

  const error = list.error ?? agents.error;
  if (error) return <Alert severity="error">{errorMessage(error)}</Alert>;
  if (!list.data || !agents.data) {
    return (
      <Box sx={{ display: 'grid', placeItems: 'center', py: 6 }}>
        <CircularProgress size={24} aria-label="Loading" />
      </Box>
    );
  }
  const vobiz = list.data.connections.filter((c) => c.provider === 'vobiz' && c.active);
  const connection = vobiz.find((c) => c.isDefault) ?? vobiz[0];
  const manager = list.data.canManage || (list.data.manages ?? []).includes('voice');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Which members may call, and from which number. Calling itself happens in the apps; here you only choose who may." />
      <ScrollBox label="People who call">
        <Table size="small" aria-label="People who call">
          <TableHead>
            <TableRow>
              <TableCell>Person</TableCell>
              <TableCell>Number shown</TableCell>
              <TableCell>State</TableCell>
              <TableCell />
            </TableRow>
          </TableHead>
          <TableBody>
            {agents.data.agents.map((a) => (
              <TableRow key={a.email}>
                <TableCell>{a.email}</TableCell>
                <TableCell>{a.callerId || 'The connection’s'}</TableCell>
                <TableCell>
                  <Chip size="small" label={state(a).label} color={state(a).color} />
                </TableCell>
                <TableCell align="right">{manager && <Button onClick={() => setOpen(a)}>{`Set up ${a.email}`}</Button>}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </ScrollBox>
      {connection && <BrowserCalls org={org.slug} connection={connection} manager={manager} onDone={list.reload} />}
      {connection ? <Numbers key={connection.id} org={org.slug} connection={connection.id} manager={manager} /> : <Typography color="text.secondary">Connect Vobiz under Connections, in Communications, to see its applications and numbers.</Typography>}
      {open && (
        <AgentDialog
          org={org.slug} agent={open} onClose={() => setOpen(null)}
          onDone={() => {
            setOpen(null);
            agents.reload();
          }}
        />
      )}
    </Stack>
  );
}
