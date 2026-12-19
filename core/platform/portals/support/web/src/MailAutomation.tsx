/**
 * Mail automation: the support mailboxes and what happens to an email that arrives in one. Each mailbox opens a
 * ticket (or a problem report) and answers the sender with its reply, which must carry the ticket reference.
 * Owners and admins change the rule in three steps: the mailbox, the reply (with a preview, worded by AI when that is
 * on), the reply time; they also keep its word rules and its incoming address (MailSorting.tsx). Below them, the latest emails with what became of each.
 */
import {
  canManage, Card, type DataColumn, errorMessage, formatDateTime, FormDialog, FormNumber, FormSelect, FormSwitch, FormText, moduleApi, type PortalRecord, request, ScrollBox,
  SectionHeader, sectionPath, useApi, usePortal, useSchemaForm, Wizard,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, useRef, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { addressesPath, num, previewMail, saveMailRule, str, threadsPath, type ConnectedInbox, type MailSources, type MailThread } from './api.ts';
import { Chip, Empty, Loading, Problem } from './common.tsx';
import { useLiveReload } from './live.ts';
import { IncomingAddress, rowsOf, WordRules } from './MailSorting.tsx';
import { QueueTable, type Cells } from './QueueTable.tsx';
import { mailboxSchema, mailRuleSchema } from './schemas.ts';

const TICKET_TYPES = [
  { value: 'support', label: 'A support ticket' },
  { value: 'problem', label: 'A problem report' },
];
export const VARIABLES = ['{{sender_name}}', '{{sender_email}}', '{{ticket_no}}', '{{subject}}', '{{sla}}', '{{sla_min_hours}}', '{{sla_max_hours}}', '{{mailbox}}'];

const BY_ADDRESS = { field: 'mailbox', dir: 'asc' } as const;
const SHOWN = ['mailbox', 'ticketType', 'active', 'lastReceivedAt'];
const CELLS: Cells = {
  mailbox: (m) => `${str(m.values.mailbox)}${str(m.values.displayName) ? ` (${str(m.values.displayName)})` : ''}`,
  ticketType: (m) => TICKET_TYPES.find((t) => t.value === m.values.ticketType)?.label ?? '—',
  active: (m) => <Chip value={m.values.active === false ? 'closed' : 'active'} />,
  lastReceivedAt: (m) => (
    <>
      {str(m.values.lastReceivedAt) ? formatDateTime(str(m.values.lastReceivedAt)) : 'None yet'}
      {str(m.values.lastError) && <Typography variant="caption" color="error" component="p">{str(m.values.lastError)}</Typography>}
    </>
  ),
};
const replyTime = (m: PortalRecord) => `${num(m.values.slaMinHours) ?? 24}–${num(m.values.slaMaxHours) ?? 48} hours`;

/** How a mailbox gets its emails, and whether the email account behind it still works. */
function wayOf(m: PortalRecord, inbox: ConnectedInbox | undefined, address: boolean): string {
  const account = !inbox ? 'Connected inbox, no email heard yet' : { connected: 'Connected inbox', failed: 'Connected inbox stopped working', expiring: 'Connected inbox, sign-in ends soon' }[inbox.state];
  return [m.values.fromInbox === true && account, address && 'In use'].filter(Boolean).join(', ') || 'None';
}

export function MailAutomation({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const table = useRef<(() => void) | null>(null);
  const [editing, setEditing] = useState<PortalRecord | null>(null);
  const [adding, setAdding] = useState(false);
  const [sorting, setSorting] = useState<PortalRecord | null>(null);
  const [addressing, setAddressing] = useState<PortalRecord | null>(null);
  const addresses = useApi<MailSources>(addressesPath(org.slug));
  const waiting = addresses.data?.inboxes?.filter((i) => !i.taken) ?? [];
  const broken = addresses.data?.inboxes?.filter((i) => i.taken && i.state !== 'connected') ?? [];
  const addressOf = (m: PortalRecord) => addresses.data?.items.find((a) => a.mailbox === m.id);
  const more = useMemo<DataColumn<PortalRecord>[]>(() => {
    const inboxOf = (m: PortalRecord) => addresses.data?.inboxes?.find((i) => i.mailbox === str(m.values.mailbox).toLowerCase());
    const way = (m: PortalRecord) => wayOf(m, inboxOf(m), Boolean(addresses.data?.items.some((a) => a.mailbox === m.id)));
    return [
      { field: 'replyTime', header: 'Reply time', sortable: false, filterable: false, value: replyTime },
      { field: 'wordRules', header: 'Word rules', sortable: false, filterable: false, value: (m) => rowsOf(m).length || 'None' },
      {
        field: 'incoming', header: 'Incoming emails', sortable: false, filterable: false, value: way,
        render: (m) => {
          const why = m.values.fromInbox === true ? inboxOf(m)?.why : null;
          return <>{way(m)}{why && <Typography variant="caption" color="error" component="p">{why}</Typography>}</>;
        },
      },
    ];
  }, [addresses.data]);
  const actions = useCallback((m: PortalRecord) => (
    <Stack direction="row" sx={{ justifyContent: 'flex-end' }}>
      <Button size="small" onClick={() => setEditing(m)}>Change rule</Button>
      {m.values.ticketType !== 'problem' && <Button size="small" onClick={() => setSorting(m)}>Word rules</Button>}
      <Button size="small" onClick={() => setAddressing(m)}>Address</Button>
    </Stack>
  ), []);

  if (editing) {
    return (
      <RuleWizard
        mailbox={editing}
        onDone={() => {
          setEditing(null);
          addresses.reload();
        }}
      />
    );
  }

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Emails to these addresses open a ticket and get an answer straight away."
        actions={manager && <Button variant="contained" color="inherit" onClick={() => setAdding(true)}>Add mailbox</Button>}
      />
      {!manager && <Alert severity="info">Only owners and admins change mail automation.</Alert>}
      {manager && waiting.length > 0 && (
        <Alert severity="info">
          Integrations reads {waiting.map((i) => i.mailbox).join(', ')}, and Support takes none of those emails. To take them, add the address as a mailbox and choose the connected inbox in its rule.
        </Alert>
      )}
      {broken.length > 0 && (
        <Alert severity="warning">
          {broken.map((i) => `${i.mailbox}: ${i.state === 'failed' ? 'its email account stopped working' : 'the sign-in of its email account ends soon'}`).join('. ')}. An admin puts it right in Integrations.
        </Alert>
      )}
      <QueueTable
        module="mailboxes"
        ariaLabel="Mailboxes"
        shown={SHOWN}
        cells={CELLS}
        createdLabel="Added"
        sort={BY_ADDRESS}
        more={more}
        actions={manager ? actions : undefined}
        nameField="mailbox"
        reloadRef={table}
        emptyText="No support mailboxes match."
        searchPlaceholder="Address or name"
      />
      <Threads />
      {sorting && <WordRules mailbox={sorting} onClose={() => setSorting(null)} onDone={() => { setSorting(null); table.current?.(); }} />}
      {addressing && <IncomingAddress mailbox={addressing} address={addressOf(addressing)} onClose={() => setAddressing(null)} onChanged={addresses.reload} />}
      {adding && <AddMailbox onClose={() => setAdding(false)} onDone={() => { setAdding(false); table.current?.(); }} />}
    </Stack>
  );
}

/** The latest emails the mailboxes took, and how each one's ticket or report stands. */
function Threads() {
  const { org } = usePortal();
  const list = useApi<{ items: MailThread[] }>(threadsPath(org.slug));
  useLiveReload(['outbox', 'tickets', 'problems'], list.reload);
  const about = (t: MailThread) => {
    const section = t.ticket ? 'tickets' : 'problems';
    const id = t.ticket ?? t.problem;
    if (!id) return t.reference ?? '—';
    const query = new URLSearchParams({ [t.ticket ? 'ticket' : 'problem']: id }).toString();
    return <Link component={RouterLink} to={`${sectionPath(org.slug, section)}?${query}`}>{t.reference ?? 'Open'}</Link>;
  };
  return (
    <Card title="Latest emails">
      {list.error && !list.data ? <Problem error={list.error} retry={list.reload} /> : !list.data ? <Loading /> : !list.data.items.length ? (
        <Empty>No emails yet.</Empty>
      ) : (
        <ScrollBox label="Latest emails">
          <Table size="small" aria-label="Latest emails">
            <TableHead>
              <TableRow>
                <TableCell>From</TableCell>
                <TableCell>Subject</TableCell>
                <TableCell>Opened</TableCell>
                <TableCell>Status</TableCell>
                <TableCell>Reply</TableCell>
                <TableCell>Arrived</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.data.items.map((t) => (
                <TableRow key={t.id}>
                  <TableCell>{t.fromName || t.fromEmail || '—'}</TableCell>
                  <TableCell>{t.subject ?? '—'}</TableCell>
                  <TableCell>{about(t)}</TableCell>
                  <TableCell><Chip value={t.status} /></TableCell>
                  <TableCell><Chip value={t.reply} />{t.byAi ? ' Worded by AI' : ''}</TableCell>
                  <TableCell>{formatDateTime(t.at)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
    </Card>
  );
}

function AddMailbox({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(mailboxSchema, {
    defaultValues: { mailbox: '', displayName: '' },
    onSubmit: async (values) => {
      await request(moduleApi(org.slug, 'mailboxes'), { method: 'POST', body: { values } });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Add mailbox" submitLabel="Add" onClose={onClose}>
      <FormText name="mailbox" label="Mailbox address" size="small" />
      <FormText name="displayName" label="Display name" size="small" />
    </FormDialog>
  );
}

export function RuleWizard({ mailbox, onDone }: Readonly<{ mailbox: PortalRecord; onDone: () => void }>) {
  const { org } = usePortal();
  const v = mailbox.values;
  const form = useSchemaForm(mailRuleSchema, {
    defaultValues: {
      active: v.active !== false,
      fromInbox: v.fromInbox === true,
      ticketType: str(v.ticketType) || 'support',
      replyTemplate: str(v.replyTemplate),
      aiEnabled: v.aiEnabled === true,
      slaMinHours: String(num(v.slaMinHours) ?? 24),
      slaMaxHours: String(num(v.slaMaxHours) ?? 48),
    },
    onSubmit: async (rule) => {
      await saveMailRule(org.slug, mailbox.id, { ...rule, version: mailbox.version });
      onDone();
    },
  });
  const [preview, setPreview] = useState<{ text: string; byAi: boolean; note?: string } | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [previewProblem, setPreviewProblem] = useState<string | null>(null);

  const showPreview = async () => {
    setPreviewProblem(null);
    setPreviewing(true);
    try {
      const { replyTemplate, aiEnabled, slaMinHours, slaMaxHours } = form.getValues();
      setPreview(await previewMail(org.slug, { mailbox: str(v.mailbox), replyTemplate, slaMinHours: Number(slaMinHours) || 24, slaMaxHours: Number(slaMaxHours) || 48, aiEnabled }));
    } catch (error) {
      setPreviewProblem(errorMessage(error));
    } finally {
      setPreviewing(false);
    }
  };

  return (
    <Stack spacing={2}>
      <SectionHeader title={`Mail rule · ${str(v.mailbox)}`} description="What happens when an email arrives in this mailbox." />
      <Wizard
        form={form}
        submitLabel="Save rule"
        onCancel={onDone}
        steps={[
          {
            label: 'Mailbox',
            content: (
              <Stack spacing={1.5}>
                <FormSwitch name="active" label="Answer new emails automatically" />
                <FormSwitch
                  name="fromInbox"
                  label="Take the emails of the connected inbox"
                  hint={`Connect ${str(v.mailbox)} in Integrations (Gmail or Microsoft 365) with Read incoming email on. Every new email then opens or answers a ticket. Newsletters, automatic replies and your own emails do not.`}
                />
                <FormSelect name="ticketType" label="Each new email opens" size="small" options={TICKET_TYPES} />
              </Stack>
            ),
          },
          {
            label: 'Reply',
            fields: ['replyTemplate'],
            content: (
              <Stack spacing={1.5}>
                <FormText name="replyTemplate" label="Reply message" size="small" multiline minRows={6} hint={`You can use ${VARIABLES.join(' ')}`} />
                <FormSwitch name="aiEnabled" label="Let AI word the reply (falls back to this message)" />
                <Box><Button size="small" disabled={previewing} onClick={() => void showPreview()}>{previewing ? 'Writing…' : 'Preview'}</Button></Box>
                {previewProblem && <Alert severity="error">{previewProblem}</Alert>}
                {preview?.note && <Alert severity="warning">{preview.note}</Alert>}
                {preview !== null && (
                  <Paper variant="outlined" sx={{ p: 1.5 }} aria-label="Preview">
                    {preview.byAi && <Typography variant="caption" color="text.secondary">Worded by AI for a sample email</Typography>}
                    <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{preview.text}</Typography>
                  </Paper>
                )}
              </Stack>
            ),
          },
          {
            label: 'Reply time',
            fields: ['slaMinHours', 'slaMaxHours'],
            content: (
              <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
                <FormNumber name="slaMinHours" label="Shortest (hours)" size="small" />
                <FormNumber name="slaMaxHours" label="Longest (hours)" size="small" hint="The reply promises an answer within this time." />
              </Stack>
            ),
          },
        ]}
      />
    </Stack>
  );
}
