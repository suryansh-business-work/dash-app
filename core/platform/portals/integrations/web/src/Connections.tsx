import { SectionHeader, errorMessage, useApi, usePortal } from '@dashapp/platform-ui';
import AddCommentOutlinedIcon from '@mui/icons-material/AddCommentOutlined';
import CheckCircleIcon from '@mui/icons-material/CheckCircle';
import FileDownloadOutlinedIcon from '@mui/icons-material/FileDownloadOutlined';
import FileUploadOutlinedIcon from '@mui/icons-material/FileUploadOutlined';
import SearchIcon from '@mui/icons-material/Search';
import {
  Alert,
  Box,
  Button,
  CircularProgress,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  InputAdornment,
  Snackbar,
  Stack,
  Tab,
  Tabs,
  TextField,
  Typography,
  type Theme,
} from '@mui/material';
import { useEffect, useMemo, useState } from 'react';
import { askStatus, attentionPath, authorize, connectionsPath, deleteConnection, makeDefault, readBalance, readMail, readSocial, revokeWarmup, setActive, syncTemplates, testConnection } from './api.ts';
import { CostDialog, ModelsDialog, NumberDialog, SlackDialog } from './AccountDialogs.tsx';
import { Attention } from './Attention.tsx';
import { ConnectDialog } from './ConnectDialog.tsx';
import { creditText, type RowAction } from './ConnectionRow.tsx';
import { CallRecordsDialog, CallsDialog, DiagnosticsDialog, WebhookLogDialog } from './LogDialogs.tsx';
import { MapPreview } from './MapPreview.tsx';
import { Overview } from './Overview.tsx';
import { PagesDialog } from './PagesDialog.tsx';
import { RatesDialog } from './RatesDialog.tsx';
import { ReceiveDialog } from './ReceiveDialog.tsx';
import { RequestDialog } from './RequestDialog.tsx';
import { SendTestDialog } from './SendTestDialog.tsx';
import { SlotPanel } from './SlotPanel.tsx';
import { TestLogDialog } from './TestLogDialog.tsx';
import { ExportDialog, ImportDialog } from './TransferDialogs.tsx';
import { slotOf, type AttentionItem, type Connection, type ConnectionList, type Group, type Provider, type Registry, type Slot } from './types.ts';
import { UploadDialog } from './UploadDialog.tsx';

const OVERVIEW = 'overview';

/** Dialogs that only show one connection. */
const LISTS = {
  log: TestLogDialog,
  receive: ReceiveDialog,
  diagnostics: DiagnosticsDialog,
  webhooks: WebhookLogDialog,
  calls: CallsDialog,
  records: CallRecordsDialog,
  slack: SlackDialog,
  number: NumberDialog,
  costs: CostDialog,
  models: ModelsDialog,
  rates: RatesDialog,
  pages: PagesDialog,
};

type Dialogs =
  | { kind: 'connect'; provider: Provider; connection?: Connection }
  | { kind: 'send' | 'upload'; provider: Provider; connection: Connection }
  | { kind: 'delete' | 'revoke' | keyof typeof LISTS; connection: Connection }
  | { kind: 'export'; only?: Connection }
  | { kind: 'import' | 'request' }
  | null;

type Notice = { ok: boolean; text: string };

/** Sets or removes query parameters in place (a tab is a view of the page, not a new history entry). */
function replaceQuery(changes: Record<string, string | null>) {
  const q = new URLSearchParams(window.location.search);
  for (const [key, value] of Object.entries(changes)) {
    if (value === null) q.delete(key);
    else q.set(key, value);
  }
  const search = q.toString();
  // Keep the router's own history state, so Back and the router still agree.
  window.history.replaceState(window.history.state, '', `${window.location.pathname}${search ? `?${search}` : ''}${window.location.hash}`);
}

/** The open group and slot, kept in the URL (`?group=messaging&slot=sms`) so a reload or a shared link opens the same tab. */
function useTabsInUrl() {
  const [tab, setTabState] = useState(() => new URLSearchParams(window.location.search).get('group') ?? OVERVIEW);
  const [slotTab, setSlotState] = useState<string | null>(() => new URLSearchParams(window.location.search).get('slot'));
  const open = (group: string, slot: string | null) => {
    setTabState(group);
    setSlotState(slot);
    replaceQuery({ group: group === OVERVIEW ? null : group, slot });
  };
  const setSlotTab = (slot: string) => {
    setSlotState(slot);
    replaceQuery({ slot });
  };
  return { tab, slotTab, open, setSlotTab };
}

/** Reads `?connected=` / `?error=` left by the OAuth callback, then removes them from the address bar. */
function useReturnNotice(): Notice | null {
  const [notice] = useState(() => {
    const q = new URLSearchParams(window.location.search);
    const error = q.get('error');
    if (error !== null) return { ok: false, text: error || 'Authorization failed.' };
    if (q.has('connected')) return { ok: true, text: 'Authorized. The connection is ready.' };
    return null;
  });
  useEffect(() => {
    if (notice) replaceQuery({ connected: null, error: null });
  }, [notice]);
  return notice;
}

/**
 * Vertical on wide screens, a scrolling row on phones: the same tabs, laid out by CSS. The rail and the selected tab
 * use the same divider and accent as the super-admin Integrations page, so both read as one design.
 */
const groupTabs = {
  borderRight: { md: 1 },
  borderBottom: { xs: 1, md: 0 },
  borderColor: 'divider',
  '& .MuiTabs-indicator': { display: 'none' },
  '& .MuiTabs-scroller': { overflowX: { xs: 'auto', md: 'hidden' } },
  '& .MuiTabs-list': { flexDirection: { xs: 'row', md: 'column' }, gap: 0.25, pr: { md: 1 }, pb: { xs: 0.5, md: 0 } },
  '& .MuiTab-root': { alignItems: 'flex-start', textAlign: 'left', minHeight: 0, py: 0.75, px: 1.25, borderRadius: 1, textTransform: 'none', minWidth: 0, whiteSpace: 'nowrap' },
  '& .MuiTab-root.Mui-selected': { bgcolor: 'action.selected', color: 'primary.dark', boxShadow: (t: Theme) => `inset 2px 0 0 ${t.palette.primary.main}` },
} as const;

function GroupLabel({ name, ready, total }: Readonly<{ name: string; ready: number; total: number }>) {
  return (
    <Box component="span" sx={{ display: 'block' }}>
      <Typography variant="subtitle2" component="span" sx={{ display: 'block' }}>
        {name}
      </Typography>
      <Typography variant="caption" color={ready === total ? 'success.main' : 'text.secondary'}>
        {ready} of {total} in use
      </Typography>
    </Box>
  );
}

const matches = (q: string, ...texts: string[]) => texts.some((t) => t.toLowerCase().includes(q));

/** Every provider the organization can connect, by group and slot; in each slot only the default, switched-on connection is used. */
export function Connections({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const registry = useApi<Registry>('/api/integrations/providers');
  const list = useApi<ConnectionList>(connectionsPath(org.slug));
  const attention = useApi<{ items: AttentionItem[] }>(attentionPath(org.slug));
  const notice = useReturnNotice();
  const { tab, slotTab, open, setSlotTab } = useTabsInUrl();
  const [query, setQuery] = useState('');
  const [dialog, setDialog] = useState<Dialogs>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [toast, setToast] = useState<Notice | null>(notice);
  const [mapVersion, setMapVersion] = useState(0);

  const providers = useMemo(() => new Map((registry.data?.providers ?? []).map((p) => [p.id, p])), [registry.data]);
  const slots = useMemo(() => new Map((registry.data?.slots ?? []).map((s) => [s.id, s])), [registry.data]);

  if (registry.error || list.error) {
    return <Alert severity="error">{errorMessage(registry.error ?? list.error)}</Alert>;
  }
  if (!registry.data || !list.data) {
    return (
      <Box sx={{ display: 'grid', placeItems: 'center', py: 6 }}>
        <CircularProgress size={24} />
      </Box>
    );
  }

  const { groups, redirectUri } = registry.data;
  // A connection to a provider the registry no longer lists is not shown.
  const connections = list.data.connections.filter((c) => providers.has(c.provider));
  const canManage = list.data.canManage;
  // Members named for a group change the connections of its slots, and nothing else.
  const manages = list.data.manages ?? [];
  const inSlot = (id: string) => connections.filter((c) => c.slot === id);
  const offered = (id: string) => registry.data!.providers.filter((p) => slotOf(p) === id);
  const used = (g: Group) => g.slots.filter((s) => connections.some((c) => c.slot === s && c.inUse)).length;
  const group = groups.find((g) => g.id === tab);
  const activeSlot = group ? (group.slots.includes(slotTab ?? '') ? slotTab! : group.slots[0]) : null;

  const refresh = () => {
    list.reload();
    attention.reload();
    setMapVersion((v) => v + 1);
  };

  async function run(id: string, action: () => Promise<Notice | void>) {
    setBusy(id);
    try {
      const result = await action();
      if (result) setToast(result);
    } catch (err) {
      setToast({ ok: false, text: errorMessage(err) });
    } finally {
      setBusy(null);
      refresh();
    }
  }

  const test = (c: Connection) =>
    run(c.id, async () => {
      const res = await testConnection(org.slug, c.id);
      return { ok: res.ok, text: res.message };
    });
  const startAuthorize = (c: Connection) => run(c.id, () => authorize(org.slug, c.id));

  function act(c: Connection, action: RowAction) {
    const provider = providers.get(c.provider)!;
    const slotName = slots.get(c.slot)!.name;
    switch (action) {
      case 'test':
        return void test(c);
      case 'authorize':
        return void startAuthorize(c);
      case 'default':
        return void run(c.id, async () => {
          await makeDefault(org.slug, c.id);
          return { ok: true, text: `${c.name} is now the default for ${slotName}.` };
        });
      case 'on':
      case 'off':
        return void run(c.id, async () => {
          await setActive(org.slug, c.id, action === 'on');
          return { ok: true, text: action === 'on' ? `${c.name} switched on.` : `${c.name} switched off: nothing sends through it.` };
        });
      case 'send':
      case 'upload':
        return setDialog({ kind: action, provider, connection: c });
      case 'edit':
        return setDialog({ kind: 'connect', provider, connection: c });
      case 'remove':
        return setDialog({ kind: 'delete', connection: c });
      case 'revoke':
        return setDialog({ kind: 'revoke', connection: c });
      case 'balance':
        return void run(c.id, async () => {
          const { balance, low } = await readBalance(org.slug, c.id);
          return { ok: !low, text: `${c.name} has ${creditText(balance)} left${low ? ': top it up before sends fail.' : '.'}` };
        });
      case 'templates':
        return void run(c.id, async () => {
          const { count, busy: already } = await syncTemplates(org.slug, c.id);
          return { ok: true, text: already ? 'The templates are being read already.' : `${count} ${count === 1 ? 'template' : 'templates'} read from ${provider.name}.` };
        });
      case 'mail':
        return void run(c.id, async () => {
          const { told, busy: already, started } = await readMail(org.slug, c.id);
          if (already) return { ok: true, text: 'The inbox is being read already.' };
          return { ok: true, text: started ? 'From now on new mails are told to the portals.' : `${told} new ${told === 1 ? 'mail' : 'mails'}.` };
        });
      case 'social':
        return void run(c.id, async () => {
          const { told, busy: already } = await readSocial(org.slug, c.id);
          return { ok: true, text: already ? 'The account is being read already.' : `Read. New comments, chats and mentions: ${told}.` };
        });
      case 'status':
        return void run(c.id, async () => {
          const { asked, news } = await askStatus(org.slug, c.id);
          return { ok: true, text: asked === 0 ? 'Nothing is waiting for news.' : `Asked about ${asked}: ${news} with news.` };
        });
      case 'log':
      case 'receive':
      case 'diagnostics':
      case 'webhooks':
      case 'calls':
      case 'records':
      case 'slack':
      case 'number':
      case 'costs':
      case 'models':
      case 'rates':
      case 'pages':
        return setDialog({ kind: action, connection: c });
      case 'download':
        return setDialog({ kind: 'export', only: c });
    }
  }

  const panel = (slot: Slot, shown: Provider[]) => (
    <SlotPanel
      key={slot.id}
      slot={slot}
      providers={shown}
      known={providers}
      connections={inSlot(slot.id)}
      canManage={canManage || manages.includes(slot.id)}
      busy={busy}
      act={act}
      onConnect={(p) => setDialog({ kind: 'connect', provider: p })}
    >
      {slot.id === 'maps' && <MapPreview org={org.slug} version={mapVersion} />}
    </SlotPanel>
  );

  const q = query.trim().toLowerCase();
  const results = q
    ? groups
        .flatMap((g) => g.slots)
        .map((id) => {
          const slot = slots.get(id)!;
          const shown = offered(id).filter((p) => matches(q, p.name, p.summary, slot.name));
          const named = inSlot(id).some((c) => matches(q, c.name));
          return shown.length > 0 || named ? panel(slot, shown) : null;
        })
        .filter(Boolean)
    : [];

  let content;
  if (q) {
    content = results.length > 0 ? <Stack spacing={3}>{results}</Stack> : <Typography color="text.secondary">Nothing matches “{query.trim()}”. Request it with the button above.</Typography>;
  } else if (!group) {
    content = (
      <Stack spacing={2.5}>
        {attention.error && <Alert severity="warning">What needs attention could not be read: {errorMessage(attention.error)}</Alert>}
        <Attention items={attention.data?.items ?? []} connections={connections} canManage={canManage} busy={busy} act={act} />
        <Overview
          groups={groups}
          slots={slots}
          providers={providers}
          connections={connections}
          onOpen={(g, s) => open(g, s)}
        />
      </Stack>
    );
  } else {
    content = (
      <Stack spacing={1.5}>
        <Box>
          <Typography variant="h2">{group.name}</Typography>
          <Typography variant="body2" color="text.secondary">
            {group.summary}
          </Typography>
        </Box>
        {group.slots.length > 1 && (
          <Tabs value={activeSlot} onChange={(_, v: string) => setSlotTab(v)} variant="scrollable" allowScrollButtonsMobile aria-label={`${group.name} kinds`} sx={{ borderBottom: 1, borderColor: 'divider', minHeight: 40 }}>
            {group.slots.map((id) => {
              const name = slots.get(id)!.name;
              const ready = connections.some((c) => c.slot === id && c.inUse);
              return (
                <Tab
                  key={id}
                  value={id}
                  label={name}
                  aria-label={ready ? `${name}, in use` : name}
                  icon={ready ? <CheckCircleIcon color="success" sx={{ fontSize: 16 }} /> : undefined}
                  iconPosition="start"
                  sx={{ minHeight: 40, textTransform: 'none' }}
                />
              );
            })}
          </Tabs>
        )}
        {panel(slots.get(activeSlot!)!, offered(activeSlot!))}
      </Stack>
    );
  }

  const ListOf = dialog && dialog.kind in LISTS ? LISTS[dialog.kind as keyof typeof LISTS] : null;
  const editing = dialog?.kind === 'connect' ? dialog : null;

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Connect a provider once and every portal in this organization uses it. Each slot sends through its default connection, or through one kept for the asking portal."
        actions={
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <Button startIcon={<AddCommentOutlinedIcon />} onClick={() => setDialog({ kind: 'request' })}>
              Request an integration
            </Button>
            {canManage && (
              <>
                <Button startIcon={<FileUploadOutlinedIcon />} onClick={() => setDialog({ kind: 'import' })}>
                  Upload
                </Button>
                <Button variant="outlined" startIcon={<FileDownloadOutlinedIcon />} onClick={() => setDialog({ kind: 'export' })} disabled={connections.length === 0}>
                  Download all
                </Button>
              </>
            )}
          </Stack>
        }
      />

      <TextField
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        placeholder="Search providers and connections"
        size="small"
        sx={{ maxWidth: 420 }}
        slotProps={{
          htmlInput: { 'aria-label': 'Search providers and connections' },
          input: {
            startAdornment: (
              <InputAdornment position="start">
                <SearchIcon fontSize="small" />
              </InputAdornment>
            ),
          },
        }}
      />

      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: '220px minmax(0, 1fr)' }, gap: { xs: 1.5, md: 3 }, alignItems: 'start' }}>
        <Tabs
          orientation="vertical"
          value={q ? false : (group?.id ?? OVERVIEW)}
          onChange={(_, v: string) => {
            open(v, null);
            setQuery('');
          }}
          aria-label="Integration groups"
          sx={groupTabs}
        >
          {[{ id: OVERVIEW, name: 'In use', ready: groups.reduce((n, g) => n + used(g), 0), total: groups.reduce((n, g) => n + g.slots.length, 0) }, ...groups.map((g) => ({ id: g.id, name: g.name, ready: used(g), total: g.slots.length }))].map((t) => (
            <Tab key={t.id} value={t.id} label={<GroupLabel name={t.name} ready={t.ready} total={t.total} />} />
          ))}
        </Tabs>
        <Box role="tabpanel" sx={{ minWidth: 0 }}>
          {content}
        </Box>
      </Box>

      {editing && (
        <ConnectDialog
          org={org.slug}
          provider={editing.provider}
          slot={slots.get(slotOf(editing.provider))}
          redirectUri={redirectUri}
          connection={editing.connection}
          onClose={() => setDialog(null)}
          onSaved={(saved) => {
            setDialog(null);
            // Sign-in providers go to their consent screen; everything else is checked with the provider straight away.
            if (saved.status === 'needs-authorization' && editing.provider.auth === 'oauth') {
              void startAuthorize(saved);
            } else {
              void test(saved);
            }
          }}
        />
      )}
      {dialog?.kind === 'send' && <SendTestDialog org={org.slug} connection={dialog.connection} provider={dialog.provider} onClose={() => setDialog(null)} onSent={refresh} />}
      {dialog?.kind === 'upload' && <UploadDialog org={org.slug} connection={dialog.connection} onClose={() => setDialog(null)} onDone={refresh} />}
      {ListOf && (
        <ListOf
          org={org.slug}
          connection={(dialog as { connection: Connection }).connection}
          onClose={() => {
            setDialog(null);
            // A default channel or a model may have been chosen: the next edit needs the new version.
            refresh();
          }}
        />
      )}
      {dialog?.kind === 'export' && <ExportDialog org={org.slug} only={dialog.only} count={connections.length} onClose={() => setDialog(null)} />}
      {dialog?.kind === 'import' && <ImportDialog org={org.slug} onClose={() => setDialog(null)} onDone={refresh} />}
      {dialog?.kind === 'request' && <RequestDialog org={org.slug} groups={groups} initialGroup={group?.id ?? 'other'} onClose={() => setDialog(null)} />}
      {dialog?.kind === 'delete' && (
        <Dialog open onClose={() => setDialog(null)} maxWidth="xs" fullWidth>
          <DialogTitle>Remove {dialog.connection.name}?</DialogTitle>
          <DialogContent>
            <Typography variant="body2" color="text.secondary">
              Its keys are deleted. If it is the default, the oldest switched-on connection in {slots.get(dialog.connection.slot)!.name} takes over; with none, nothing there sends until you add one. Past deliveries and tests stay in the logs.
            </Typography>
          </DialogContent>
          <DialogActions>
            <Button onClick={() => setDialog(null)}>Cancel</Button>
            <Button
              color="error"
              variant="contained"
              onClick={() => {
                const c = dialog.connection;
                setDialog(null);
                void run(c.id, async () => {
                  await deleteConnection(org.slug, c.id);
                  return { ok: true, text: `${c.name} removed.` };
                });
              }}
            >
              Remove
            </Button>
          </DialogActions>
        </Dialog>
      )}
      {dialog?.kind === 'revoke' && (
        <Dialog open onClose={() => setDialog(null)} maxWidth="xs" fullWidth>
          <DialogTitle>Revoke Google access for {dialog.connection.name}?</DialogTitle>
          <DialogContent>
            <Typography variant="body2" color="text.secondary">
              Google ends the permission of the app for this account and its keys are deleted here. Email warm-up, and anything else that reads or sends through the mailbox, stops until you authorize it again. A mailbox that was added from Communications is removed.
            </Typography>
          </DialogContent>
          <DialogActions>
            <Button onClick={() => setDialog(null)}>Cancel</Button>
            <Button
              color="error"
              variant="contained"
              onClick={() => {
                const c = dialog.connection;
                setDialog(null);
                void run(c.id, async () => {
                  const { removed, note } = await revokeWarmup(org.slug, c.id);
                  return { ok: !note, text: `${c.name}: access revoked${removed ? ' and the mailbox removed' : ''}.${note ? ` ${note}` : ''}` };
                });
              }}
            >
              Revoke
            </Button>
          </DialogActions>
        </Dialog>
      )}
      <Snackbar open={!!toast} autoHideDuration={6000} onClose={() => setToast(null)} anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }}>
        {toast ? (
          <Alert severity={toast.ok ? 'success' : 'error'} onClose={() => setToast(null)} variant="filled" sx={{ maxWidth: 560 }}>
            {toast.text}
          </Alert>
        ) : undefined}
      </Snackbar>
    </Stack>
  );
}
