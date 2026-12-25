/**
 * My record: the signed-in person's HR record. Job, work arrangement, pay account and dates change only through HR;
 * the contact details, the emergency contact, the photo, bio and links are theirs to change (HR's record follows).
 */
import { Card, formatDate, FormDialog, FormText, KeyValues, SectionHeader, sectionPath, StatusChip, useApi, useChoices, usePortal, useSchemaForm, type PortalRecord, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { mePath, saveContact, str, num, type Me } from './api.ts';
import { AboutCard, WorkCard } from './about.tsx';
import { policiesPath, type Papers } from './desk.ts';
import { BalanceTable, Loaded, Loading, NoRecord, Problem, More } from './common.tsx';
import { contactSchema } from './schemas.ts';

const STATUS: Record<string, string> = { onboarding: 'Onboarding', active: 'Active', 'on-notice': 'On notice', exited: 'Exited' };
const day = (v: unknown) => (str(v) ? formatDate(str(v)) : null);

export function MyRecord({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const employment = useChoices('profiles', 'employmentType');
  const me = useApi<Me>(mePath(org.slug));
  const [editing, setEditing] = useState(false);

  if (me.loading && !me.data) return <Loading />;
  if (me.error && !me.data) return <Problem error={me.error} retry={me.reload} />;
  const profile = me.data?.profile;
  if (!profile) return <Stack spacing={2}><SectionHeader title={title} /><NoRecord /></Stack>;
  const v = profile.values;
  const exited = v.status === 'exited';
  const notice = num(v.noticePeriodDays);

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={str(v.name) || title}
        description={[str(v.jobTitle), str(v.department)].filter(Boolean).join(' · ') || undefined}
        actions={str(v.status) ? <StatusChip label={STATUS[str(v.status)] ?? str(v.status)} tone={exited ? 'neutral' : v.status === 'on-notice' ? 'warn' : 'good'} /> : undefined}
      />
      {exited && <Alert severity="info">Your employment has ended, so your record is read-only.</Alert>}
      <AboutCard name={str(v.name) || str(v.email)} email={str(v.email)} work={me.data!.work} readOnly={exited} onSaved={me.reload} />
      <Card title="Job">
        <KeyValues
          columns={3}
          items={[
            ['Employee code', str(v.employeeCode)],
            ['Work email', str(v.email)],
            ['Job title', str(v.jobTitle)],
            ['Department', str(v.department)],
            ['Manager', me.data?.managerName ?? str(v.managerEmail)],
            ['Location', str(v.location)],
            ['Employment', employment.label(v.employmentType)],
            ['Joined', day(v.joinDate)],
            ['Probation ends', day(v.probationEndDate)],
            ['Notice period', notice === null ? null : `${notice} days`],
            ['Last working day', day(v.exitDate)],
          ]}
        />
      </Card>
      <WorkCard work={me.data!.work} />
      <Card title="Contact" action={<Button size="small" onClick={() => setEditing(true)} disabled={exited}>Edit</Button>}>
        <KeyValues
          items={[
            ['Phone', str(v.phone)],
            ['Personal email', str(v.personalEmail)],
            ['Current address', str(v.address)],
            ['Permanent address', str(v.permanentAddress)],
            ['Emergency contact', str(v.emergencyContact)],
          ]}
        />
      </Card>
      <Card title="Salary account and tax">
        <KeyValues
          items={[
            ['Account holder', str(v.bankAccountName)],
            ['Account', str(v.bankAccountMasked)],
            ['IFSC', str(v.ifsc)],
            ['Bank', str(v.bankName)],
            ['PAN', str(v.panMasked)],
            ['UAN (provident fund)', str(v.uanMasked)],
          ]}
        />
      </Card>
      <Card title={me.data?.balances ? `Leave balances ${formatDate(me.data.balances.from)} – ${formatDate(me.data.balances.to)}` : 'Leave balances'}>
        <BalanceTable balances={me.data?.balances?.balances ?? []} />
      </Card>
      {!exited && <PapersCard />}
      {editing && (
        <ContactDialog
          profile={profile}
          onClose={() => setEditing(false)}
          onSaved={() => {
            setEditing(false);
            me.reload();
          }}
        />
      )}
    </Stack>
  );
}

/** What I accepted and signed, and what still waits; more on its own page. */
function PapersCard() {
  const { org } = usePortal();
  const state = useApi<Papers>(policiesPath(org.slug));
  return (
    <Card title="Policies and papers" action={<Button size="small" href={sectionPath(org.slug, 'policies')}>Open</Button>}>
      <Loaded state={state}>
        {({ policies, papers }) => (
          <KeyValues columns={3} items={[
            ['Policies to accept', policies.filter((p) => p.waits).length],
            ['Policies accepted', policies.filter((p) => p.acceptedAt).length],
            ['Papers to sign', papers.filter((p) => p.status === 'sent' || p.status === 'opened').length],
          ]} />
        )}
      </Loaded>
    </Card>
  );
}

export function ContactDialog({ profile, onClose, onSaved }: Readonly<{ profile: PortalRecord; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const v = profile.values;
  // What HR wrote in one line, before its parts were filled in here.
  const hrLine = str(v.emergencyName) ? '' : str(v.emergencyContact);
  const form = useSchemaForm(contactSchema, {
    defaultValues: {
      phone: str(v.phone), personalEmail: str(v.personalEmail), address: str(v.address), permanentAddress: str(v.permanentAddress),
      emergencyName: str(v.emergencyName), emergencyRelation: str(v.emergencyRelation), emergencyPhone: str(v.emergencyPhone),
    },
    onSubmit: async (values) => {
      await saveContact(org.slug, { ...values, version: profile.version });
      onSaved();
    },
  });

  return (
    <FormDialog title="Edit contact details" description="HR's record changes with yours." form={form} onClose={onClose}>
      <FormText name="phone" label="Phone" type="tel" />
      <FormText name="personalEmail" label="Personal email" type="email" />
      <More title={t('Addresses')}>
        <FormText name="address" label="Current address" multiline minRows={2} />
        <FormText name="permanentAddress" label="Permanent address" multiline minRows={2} />
      </More>
      <More title={t('Emergency contact')}>
        {hrLine && <Typography variant="body2" color="text.secondary">{`HR has: ${hrLine}. Fill in all three to replace it.`}</Typography>}
        <FormText name="emergencyName" label="Name" />
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
          <FormText name="emergencyRelation" label="Relation" />
          <FormText name="emergencyPhone" label="Their phone" type="tel" />
        </Stack>
      </More>
    </FormDialog>
  );
}
