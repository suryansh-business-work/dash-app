/** Who may track time, who manages it and what is expected of them. */
import {
  type DataColumn, DataTable, errorMessage, FormCheckboxes, FormDialog, FormNumber, FormStaff, FormSwitch, FormText, msg, notifyError, notifySuccess, numberText, relativeText, rules, t, type Tone,
  useApi, useConfirm, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { api, changePerson, endPerson, givePerson, type PersonInput, type Roster, type RosterPerson } from './api.ts';
import { Chip, Frame, hours, Loaded, MINUTE, moment, WEEK, weekOptions, weekText, While, word, More } from './common.tsx';

const days = y.array(y.string().oneOf(WEEK).defined()).defined();
export const PERSON = y.object({
  email: rules.email().required(msg('Choose a person')),
  manager: rules.email().test('self', msg('Choose somebody else than the person'), (manager, { parent }) => !manager || manager !== parent.email),
  targetMinutes: rules.whole(0, 1440).notRequired().nullable().default(null),
  ownDays: y.boolean().defined(),
  days: days.when('ownDays', { is: true, then: (list) => list.min(1, msg('Choose at least one day')) }),
  note: rules.text(500),
});

const startOf = (person: RosterPerson | null, roster: Roster) => ({
  email: person?.email ?? '', manager: person?.manager ?? '', targetMinutes: person?.targetMinutes ?? null, ownDays: Boolean(person?.days), days: person?.days ?? roster.work.days, note: person?.note ?? '',
});

/** `person`: somebody on the list; null for a new one. Somebody whose access ended gets it again. */
function PersonDialog({ person, roster, onClose, onDone }: Readonly<{ person: RosterPerson | null; roster: Roster; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const known = person?.active === true;
  const form = useSchemaForm(PERSON, {
    defaultValues: startOf(person, roster),
    onSubmit: async ({ ownDays, days: chosen, ...rest }) => {
      const input = { ...rest, days: ownDays ? chosen : null } as PersonInput;
      await (known ? changePerson : givePerson)(org.slug, input);
      notifySuccess(known ? t('Saved.') : t('Access given. An email tells the person what to do next.'));
      onDone();
    },
  });
  return (
    <FormDialog
      title={person ? person.name : t('Give access')} submitLabel={known ? undefined : t('Give access')} form={form} onClose={onClose}
      description={known ? undefined : t('Nothing is recorded before the person accepted the consent text.')}
    >
      {!person && <FormStaff name="email" label={t('Person')} required />}
      <FormStaff name="manager" label={t('Who manages their time')} hint={t('Sees their hours and screenshots and decides on their claims. Empty: the owners and admins.')} />
      <More title={t('Hours, days and note')}>
        <FormNumber name="targetMinutes" label={t('Minutes expected a day')} hint={t('Empty: {{time}}, as everybody.', { time: hours(roster.work.targetMinutes * MINUTE) })} />
        <FormSwitch name="ownDays" label={t('Working days of their own')} hint={t('Otherwise: {{days}}.', { days: weekText(roster.work.days) })} />
        <While name="ownDays"><FormCheckboxes name="days" label={t('Working days')} options={weekOptions()} /></While>
        <FormText name="note" label={t('Note')} hint={t('Optional')} multiline />
      </More>
    </FormDialog>
  );
}

/** What stands between a person and the first session. */
const ACCESS: Readonly<Record<string, [string, Tone]>> = {
  ended: [msg('Ended'), 'neutral'], consent: [msg('Has to accept the text'), 'warn'], app: [msg('Has to connect the app'), 'info'], ready: [msg('Ready'), 'good'],
};
export function accessOf(p: Pick<RosterPerson, 'active' | 'consentAt' | 'devices'>): string {
  if (!p.active) return 'ended';
  if (!p.consentAt) return 'consent';
  return p.devices > 0 ? 'ready' : 'app';
}

function Table({ roster, onOpen, onEnd }: Readonly<{ roster: Roster; onOpen: (person: RosterPerson) => void; onEnd: (person: RosterPerson) => void }>) {
  const when = (field: 'consentAt' | 'invitedAt', header: string, hidden = false): DataColumn<RosterPerson> => ({
    field, header, hidden, type: 'number', filterable: false, render: (p) => moment(p[field]), exportValue: (p) => moment(p[field]),
  });
  const target = (p: RosterPerson) => p.targetMinutes ?? roster.work.targetMinutes;
  const columns: DataColumn<RosterPerson>[] = [
    { field: 'name', header: t('Person'), hideable: false, minWidth: 150 },
    { field: 'email', header: t('Email'), hidden: true },
    { field: 'active', header: t('Access'), value: (p) => word(ACCESS, accessOf(p))[0], render: (p) => <Chip of={ACCESS} value={accessOf(p)} /> },
    { field: 'manager', header: t('Managed by'), minWidth: 150, value: (p) => p.manager || t('Owners and admins') },
    { field: 'targetMinutes', header: t('Expected a day'), type: 'number', align: 'right', value: target, render: (p) => hours(target(p) * MINUTE) },
    { field: 'days', header: t('Working days'), hidden: true, value: (p) => weekText(p.days ?? roster.work.days) },
    when('consentAt', t('Accepted the text')),
    { field: 'consentName', header: t('Signed as'), hidden: true },
    { field: 'devices', header: t('Computers'), type: 'number', align: 'right', render: (p) => numberText(p.devices) },
    { field: 'lastSeenAt', header: t('Last heard of'), type: 'number', filterable: false, render: (p) => (p.lastSeenAt ? relativeText(new Date(p.lastSeenAt)) : '—'), exportValue: (p) => moment(p.lastSeenAt) },
    { field: 'timeZone', header: t('Time zone'), hidden: true },
    when('invitedAt', t('Access since'), true),
    ...(roster.mayEdit ? [{
      field: 'end', header: t('End access'), type: 'actions' as const,
      render: (p: RosterPerson) => p.active && <Button size="small" color="error" aria-label={t('End access of {{name}}', { name: p.name })} onClick={() => onEnd(p)}>{t('End access')}</Button>,
    }] : []),
  ];
  return (
    <DataTable
      tableId="tracker-people" ariaLabel={t('People')} columns={columns} rows={roster.people} getRowId={(p) => p.email} rowLabel={(p) => p.name}
      onRowClick={roster.mayEdit ? onOpen : undefined} emptyText={t('Nobody has tracking access yet. Give it to the first person.')}
    />
  );
}

function List({ giving, onGiven }: Readonly<{ giving: boolean; onGiven: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const state = useApi<Roster>(api(org.slug, 'people'));
  const [open, setOpen] = useState<RosterPerson | null>(null);
  const close = () => { setOpen(null); onGiven(); };
  const end = async (p: RosterPerson) => {
    const sure = await confirm({
      title: t('End the access of {{name}}?', { name: p.name }), confirmLabel: t('End access'), destructive: true,
      message: t('Recording stops and their computers are signed out. What was recorded stays, and they can still see it.'),
    });
    if (!sure) return;
    try {
      await endPerson(org.slug, p.email);
      state.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Loaded state={state}>{(roster) => (
      <>
        <Table roster={roster} onOpen={setOpen} onEnd={(p) => void end(p)} />
        {(giving || open) && <PersonDialog person={open} roster={roster} onClose={close} onDone={() => { close(); state.reload(); }} />}
      </>
    )}</Loaded>
  );
}

export function People({ title }: Readonly<{ title: string }>) {
  const [giving, setGiving] = useState(false);
  return (
    <Frame
      title={title} need="lead" description={t('Who tracks time, and what stands between them and the first session.')}
      actions={(me) => me.manages && <Button variant="contained" color="inherit" onClick={() => setGiving(true)}>{t('Give access')}</Button>}
    >
      {() => <List giving={giving} onGiven={() => setGiving(false)} />}
    </Frame>
  );
}
