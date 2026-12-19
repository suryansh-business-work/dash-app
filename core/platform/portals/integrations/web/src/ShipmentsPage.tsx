import { DetailDrawer, KeyValues, ModuleDataTable, PanelSection, SectionHeader, StatusChip, canManage, errorMessage, formatDateTime, formatMoney, notifySuccess, useConfirm, usePortal, type DataColumn, type PortalRecord, type Tone } from '@dashapp/platform-ui';
import { Alert, Button, Link, Stack, Typography } from '@mui/material';
import { useCallback, useRef, useState } from 'react';
import { parcelAction } from './api.ts';
import type { ParcelNews } from './types.ts';

const TONE: Record<string, Tone> = { delivered: 'good', 'failed-delivery': 'bad', lost: 'bad', returning: 'warn', returned: 'warn', created: 'warn', cancelled: 'neutral' };
/** Before the courier has the parcel. */
const EARLY = ['created', 'booked'];
/** Nothing more happens to these. */
const DONE = ['delivered', 'returned', 'lost', 'cancelled'];

const str = (v: unknown) => (typeof v === 'string' ? v : '');
const when = (v: unknown) => (str(v) ? formatDateTime(str(v)) : '');
const out = (url: string, text: string) =>
  url && (
    <Link href={url} target="_blank" rel="noreferrer">
      {text}
    </Link>
  );

type DrawerProps = Readonly<{ parcel: PortalRecord; label: (status: string) => string; manager: boolean; onClose: () => void; onChanged: () => void }>;

/** One parcel: where it is, its label, and what can still be done. */
function ParcelDrawer({ parcel, label, manager, onClose, onChanged }: DrawerProps) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [news, setNews] = useState<ParcelNews | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const v = { ...parcel.values, ...news };
  const status = str(v.status);
  async function act(action: 'track' | 'label' | 'cancel', said: string) {
    setBusy(true);
    setProblem('');
    try {
      const got = await parcelAction(org.slug, parcel.id, action);
      setNews((old) => ({ ...old, ...got }));
      notifySuccess(said);
      onChanged();
    } catch (err) {
      setProblem(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }
  const cancel = async () => {
    const sure = await confirm({ title: `Call back the parcel of ${str(v.order)}?`, message: 'The courier will not fetch it. The portal that asked hears of it, and the order can be booked anew.', confirmLabel: 'Call it back', cancelLabel: 'Leave it', destructive: true });
    if (sure) await act('cancel', 'The parcel is called back.');
  };
  return (
    <DetailDrawer
      open
      onClose={onClose}
      title={`Parcel of ${str(v.order)}`}
      subtitle={[v.courier, v.awb].filter(Boolean).join(' · ')}
      footer={
        manager &&
        !DONE.includes(status) && (
          <>
            {EARLY.includes(status) && (
              <Button color="error" disabled={busy} onClick={() => void cancel()}>
                Call it back
              </Button>
            )}
            {str(v.awb) && (
              <>
                <Button disabled={busy} onClick={() => void act('label', 'The label is here.')}>
                  Get the label
                </Button>
                <Button variant="contained" disabled={busy} onClick={() => void act('track', 'The courier answered.')}>
                  Where is it now
                </Button>
              </>
            )}
          </>
        )
      }
    >
      {problem && (
        <Alert severity="error" sx={{ mb: 2 }}>
          {problem}
        </Alert>
      )}
      {str(v.error) && (
        <Alert severity="warning" sx={{ mb: 2 }}>
          {str(v.error)}
        </Alert>
      )}
      <PanelSection title="Where it is">
        <KeyValues
          items={[
            ['Status', <StatusChip key="s" label={label(status)} tone={TONE[status] ?? 'info'} />],
            ['Courier says', str(v.statusText)],
            ['Pickup', str(v.pickupAt)],
            ['Expected', when(v.eta)],
            ['Delivered at', when(v.deliveredAt)],
            ['Tracking page', out(str(v.trackingUrl), 'Open')],
            ['Label', out(str(v.labelUrl), 'Open the label')],
          ]}
        />
        {news?.steps?.map((s) => (
          <Typography key={`${s.at} ${s.text}`} variant="body2" sx={{ mt: 1 }}>
            {[when(s.at), s.text, s.place].filter(Boolean).join(' · ')}
          </Typography>
        ))}
      </PanelSection>
      <PanelSection title="Booking">
        <KeyValues
          items={[
            ['Goes', v.direction === 'return' ? 'Back from the customer' : 'To the customer'],
            ['Requested by', str(v.requestedBy)],
            ['Booked at', when(v.bookedAt)],
            ['Weight', v.weightKg ? `${String(v.weightKg)} kg` : ''],
            ['To collect', v.cod ? formatMoney(Number(v.cod), str(v.currency)) : 'Nothing, it is paid'],
            ['Connection', [v.provider, v.connectionName].filter(Boolean).join(' · ')],
            ['Provider reference', str(v.reference)],
          ]}
        />
      </PanelSection>
    </DetailDrawer>
  );
}

/** Every parcel a courier was booked for. Portals book them; here people see where they are. */
export function ShipmentsPage({ title }: Readonly<{ title: string }>) {
  const { definition, session, org } = usePortal();
  const module = definition.modules.find((m) => m.id === 'shipments')!;
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const label = useCallback((status: string) => module.fields.find((f) => f.key === 'status')!.options!.find((o) => o.value === status)?.label ?? status, [module]);
  const columns = useCallback(
    (all: DataColumn<PortalRecord>[]) =>
      all.map((c) => (c.field === 'status' ? { ...c, render: (r: PortalRecord) => <StatusChip label={label(str(r.values.status))} tone={TONE[str(r.values.status)] ?? 'info'} /> } : c)),
    [label],
  );
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Parcels that portals booked through your courier connection, and where they are. The courier is asked every few hours." />
      <ModuleDataTable module={module} tableId="integrations-shipments" columns={columns} refetchRef={reload} onRowClick={setOpen} emptyText="No parcel was booked yet. A portal books one through the default courier connection." />
      {open && <ParcelDrawer key={open.id} parcel={open} label={label} manager={canManage(session, org)} onClose={() => setOpen(null)} onChanged={() => reload.current!()} />}
    </Stack>
  );
}
