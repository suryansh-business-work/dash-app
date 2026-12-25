/**
 * One person: who they are, what they open, the change of access that waits, and everything that ever changed about
 * them. The server says what the viewer may do (`can`), and why not.
 */
import {
  ActionButton, Card, DetailHero, DetailPage, Empty, EmailStatusBadge, EmailStatusProvider, fileUrl, formatDate, formatDateTime, KeyValues, Loading, Problem, sectionPath, StatTile, useApi, usePortal, type TabItem,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { allPath, LEVELS, memberHistoryPath, memberPath, str, type HistoryLine, type Page, type PersonDetail } from './api.ts';
import { YearOf } from './Activity.tsx';
import { PersonBadges } from './BadgeAwards.tsx';
import { useManager } from './common.tsx';
import { useEmailChecks } from './emailChecks.tsx';
import { PersonHealth } from './Health.tsx';
import { PersonPayments } from './Payments.tsx';
import { MyAddressBook, MyData, SignInCodes } from './OwnSettings.tsx';
import { AccessDialog, CancelDialog, PlacesDialog, placesOf, ProfileDialog, RolesDialog, TakeDialog, type Take } from './MemberDialogs.tsx';
import { ACTION, issueText, Lines, Moves, nameOf, PersonChip, RoleChip, roleLabel, StepChip, useOpens, usePortalNames } from './people.tsx';

type Open = 'profile' | 'access' | 'roles' | 'places' | 'cancel' | Take;
/** What the server only sends about people the viewer may see in full. */
type Full = Required<PersonDetail>;

export function MemberDetail({ email }: Readonly<{ email: string }>) {
  const { org, session } = usePortal();
  const answer = useApi<PersonDetail>(memberPath(org.slug, email));
  const [open, setOpen] = useState<Open | null>(null);
  const checks = useEmailChecks();
  const person = answer.data;
  const full = person?.full ? (person as Full) : null;
  const own = full?.email === session.user.email.toLowerCase();
  const tabs: TabItem[] = full
    ? [
        { value: 'details', label: 'Details', content: <Details person={full} /> },
        { value: 'access', label: 'Access', content: <Access person={full} onRoles={() => setOpen('roles')} onPlaces={() => setOpen('places')} /> },
        { value: 'activity', label: 'Activity', content: <YearOf email={full.email} /> },
        { value: 'health', label: 'Health', content: <PersonHealth email={full.email} /> },
        { value: 'payments', label: 'Payments', content: <PersonPayments email={full.email} /> },
        { value: 'badges', label: 'Badges', content: <PersonBadges email={full.email} /> },
        { value: 'history', label: 'History', content: <History key={`${full.profile?.version}/${full.waiting?.id}`} email={full.email} /> },
        ...(own
          ? [
              { value: 'codes', label: 'Sign-in codes', content: <SignInCodes email={full.email} /> },
              { value: 'addresses', label: 'Addresses', content: <MyAddressBook email={full.email} /> },
              { value: 'data', label: 'My data', content: <MyData email={full.email} /> },
            ]
          : []),
      ]
    : [];
  return (
    <EmailStatusProvider store={checks}>
      <DetailPage
        backTo={sectionPath(org.slug, 'members')}
        backLabel="Members"
        loading={answer.loading && !person}
        error={person ? null : answer.error}
        onRetry={answer.reload}
        tabs={tabs}
        tabsLabel="About this person"
        hero={person && <Hero person={person} full={full} onOpen={setOpen} />}
      >
        {full && open && (
          <Dialogs
            person={full}
            open={open}
            onClose={() => setOpen(null)}
            onDone={() => {
              setOpen(null);
              answer.reload();
            }}
          />
        )}
      </DetailPage>
    </EmailStatusProvider>
  );
}

function Dialogs({ person, open, ...rest }: Readonly<{ person: Full; open: Open; onClose: () => void; onDone: () => void }>) {
  switch (open) {
    case 'profile': return <ProfileDialog person={person} {...rest} />;
    case 'access': return <AccessDialog person={person} {...rest} />;
    case 'roles': return <RolesDialog person={person} {...rest} />;
    case 'places': return <PlacesDialog person={person} {...rest} />;
    case 'cancel': return <CancelDialog change={person.waiting!} {...rest} />;
    default: return <TakeDialog person={person} action={open} {...rest} />;
  }
}

function Hero({ person, full, onOpen }: Readonly<{ person: PersonDetail; full: Full | null; onOpen: (what: Open) => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const opens = useOpens();
  const waits = full?.waiting;
  const blocked = full?.can.why ?? (waits ? 'A change is already waiting. Take it back first.' : null);
  const act = (what: Open, label: string) => <ActionButton key={what} label={label} onClick={() => onOpen(what)} disabledReason={blocked} />;
  return (
    <Stack spacing={1.5}>
      <DetailHero
        title={nameOf(person)}
        subtitle={[person.jobTitle, person.department?.title, person.location?.title].filter(Boolean).join(' · ') || person.email}
        avatar={person.photo && fileUrl(org.slug, person.photo.id)}
        chips={<><RoleChip role={person.role} /><PersonChip status={person.status} />{manager && <EmailStatusBadge email={person.email} />}</>}
        actions={full && (
          <>
            {full.can.contact && <Button color="inherit" variant="outlined" onClick={() => onOpen('profile')}>Edit details</Button>}
            {manager && person.status === 'active' && [act('access', 'Change access'), act('suspend', 'Suspend'), act('remove', 'Remove')]}
            {manager && person.status === 'suspended' && act('restore', 'Restore')}
          </>
        )}
        stats={full && (
          <>
            <StatTile label={['suspended', 'left'].includes(full.status) ? 'Opened before' : 'Opens'} value={opens(full.role, full.portals)} />
            <StatTile label="Last seen" value={full.lastSeen ? formatDateTime(full.lastSeen) : 'Not yet'} />
            <StatTile label="Joined" value={full.joinedOn ? formatDate(full.joinedOn) : '—'} />
          </>
        )}
      />
      {full && full.issues.length > 0 && <Alert severity="error">Needs attention: {issueText(full.issues)}</Alert>}
      {waits && (
        <Alert severity="warning" action={<Button size="small" color="inherit" onClick={() => onOpen('cancel')}>Take it back</Button>}>
          {`${ACTION[waits.action]}: waiting since ${formatDateTime(waits.createdAt)}, asked by ${waits.requestedBy}. DashApp applies it.`}
        </Alert>
      )}
    </Stack>
  );
}

const line = (label: string, value: unknown): [string, string] => [label, str(value) || '—'];
const day = (label: string, value: unknown): [string, string] => [label, str(value) ? formatDate(str(value)) : '—'];

function Details({ person }: Readonly<{ person: Full }>) {
  const v = person.profile?.values ?? {};
  return (
    <Stack spacing={1.5}>
      <Card title="Contact">
        <KeyValues items={[line('Email', person.email), line('Phone', v.phone), line('WhatsApp', v.whatsapp), day('Date of birth', v.dateOfBirth), line('City', v.city), line('Address', v.address)]} />
        {str(v.bio) && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', mt: 1.5 }}>{str(v.bio)}</Typography>}
      </Card>
      <Card title="Work">
        <KeyValues items={[line('Job title', person.jobTitle), line('Department', person.department?.title), line('Location', person.location?.title), line('Manager', v.manager), day('Joined on', v.joinedOn)]} />
      </Card>
    </Stack>
  );
}

function Access({ person, onRoles, onPlaces }: Readonly<{ person: Full; onRoles: () => void; onPlaces: () => void }>) {
  const { org, session } = usePortal();
  const manager = useManager();
  const owner = session.user.admin || org.role === 'owner';
  const places = useApi<Page>(allPath(org.slug, 'locations', 'name'));
  const limited = placesOf(person);
  const named = limited.map((id) => str(places.data?.items.find((l) => l.id === id)?.values.name) || 'A place that is gone');
  const names = usePortalNames();
  const opens = useOpens();
  const levels = Object.entries(person.access).map(([portal, level]): [string, string] => [names([portal]), LEVELS.find((l) => l.value === level)!.label]);
  return (
    <Stack spacing={1.5}>
      <Card title="Role and portals">
        <KeyValues items={[['Role', roleLabel(person.role)], ['Opens', opens(person.role, person.portals)]]} />
      </Card>
      <Card title="Custom roles" action={manager && person.can.access && <Button size="small" color="inherit" onClick={onRoles}>Change custom roles</Button>}>
        {person.roles.length === 0 ? <Empty>No custom roles.</Empty> : (
          <Stack spacing={1}>
            <Typography variant="body2">{person.roles.join(', ')}</Typography>
            <KeyValues items={levels} />
          </Stack>
        )}
      </Card>
      {manager && person.role === 'admin' && (
        <Card title="Places" action={owner && <Button size="small" color="inherit" onClick={onPlaces}>Change places</Button>}>
          {limited.length === 0 ? <Empty>Not limited: this admin sees every place.</Empty> : <Typography variant="body2">{`Limited to ${named.join(', ')}. They see and change only the people, waiting lists and documents of these places.`}</Typography>}
        </Card>
      )}
      {manager && (
        <Card title="Changes of access">
          {person.changes.length === 0 ? <Empty>Nobody asked for a change yet.</Empty> : (
            <Lines
              label="Changes of access"
              heads={['When', 'Change', 'Status', 'Why', 'Asked by']}
              rows={person.changes.map((c) => ({
                id: c.id,
                cells: [formatDateTime(c.createdAt), ACTION[c.action], <StepChip key="s" step={c.status} />, [c.reason, c.response].filter(Boolean).join(' · '), c.requestedBy],
              }))}
            />
          )}
        </Card>
      )}
    </Stack>
  );
}

function History({ email }: Readonly<{ email: string }>) {
  const { org } = usePortal();
  const lines = useApi<{ items: HistoryLine[] }>(memberHistoryPath(org.slug, email));
  if (lines.error) return <Problem error={lines.error} retry={lines.reload} />;
  if (!lines.data) return <Loading />;
  return (
    <Card>
      {lines.data.items.length === 0 ? <Empty>Nothing changed yet.</Empty> : (
        <Lines
          label="History"
          heads={['When', 'What', 'Status', 'Changed', 'Why', 'By']}
          rows={lines.data.items.map((h) => ({
            id: h.id,
            cells: [formatDateTime(h.at), ACTION[h.action], <StepChip key="s" step={h.step} />, <Moves key="m" moves={h.changes} />, h.reason, h.by],
          }))}
        />
      )}
    </Card>
  );
}
