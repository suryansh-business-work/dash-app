/**
 * The dialogs of the people pages. A change of access is asked for here and waits until DashApp has applied it; the
 * details and the custom roles are saved at once. The server checks every rule again.
 */
import {
  FormAutocomplete, FormDialog, FormRecordInput, FormSelect, FormStaff, FormText, notifySuccess, recordSchema, useApi, usePortal, useSchemaForm, y, type RecordValues,
} from '@dashapp/platform-ui';
import { useState } from 'react';
import { allPath, askChange, askPortals, cancelChange, files, saveMemberPlaces, saveMemberRoles, saveProfile, str, type Change, type Page, type Person, type PersonDetail } from './api.ts';
import { PortalsField, ReasonField } from './forms.tsx';
import { nameOf, ROLE, useModule } from './people.tsx';
import { accessSchema, askPortalsSchema, maybeReason, memberPlacesSchema, memberRolesSchema, reasonSchema } from './schemas.ts';

type Done = Readonly<{ onClose: () => void; onDone: () => void }>;

/** Invites someone (`invite`: what is known about them), or gives a member another role or other portals. */
export function AccessDialog({ person, invite, onClose, onDone }: Done & Readonly<{ person?: Person; invite?: { email: string; name: string } }>) {
  const { org, session } = usePortal();
  const form = useSchemaForm(accessSchema, {
    defaultValues: { email: person?.email ?? invite?.email ?? '', name: invite?.name ?? '', role: person?.role ?? 'member', portals: person?.portals ?? [], reason: '' },
    onSubmit: async (ask) => {
      await askChange(org.slug, { ...ask, action: person ? 'access' : 'invite', portals: ask.role === 'member' ? ask.portals : [] });
      notifySuccess(person ? 'Change of access sent.' : 'Invitation sent.');
      onDone();
    },
  });
  const overOwners = session.user.admin || org.role === 'owner';
  return (
    <FormDialog
      title={person ? `Change the access of ${nameOf(person)}` : 'Invite someone'}
      description="The change waits until DashApp has applied it. You see it under Access changes."
      submitLabel={person ? 'Ask for this change' : 'Send invitation'}
      busyLabel="Sending…"
      form={form}
      onClose={onClose}
    >
      {!person && (
        <>
          <FormText name="email" label="Email" type="email" hint="They sign in with this address." />
          <FormText name="name" label="Name (optional)" />
        </>
      )}
      <FormSelect
        name="role"
        label="Role"
        hint="Owners and admins open every portal and manage people. Members open the portals you choose."
        options={Object.entries(ROLE).filter(([value]) => value !== 'owner' || overOwners).map(([value, label]) => ({ value, label }))}
      />
      {form.watch('role') === 'member' && <PortalsField hint="What they can open." />}
      <ReasonField />
    </FormDialog>
  );
}

/** A dialog that only needs the reason. */
export function WhyDialog({ title, description, submitLabel, danger, done, onClose, onDone, onSubmit }: Done & Readonly<{
  title: string; description: string; submitLabel: string; danger?: boolean; done: string; onSubmit: (reason: string) => Promise<unknown>;
}>) {
  const form = useSchemaForm(reasonSchema, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => {
      await onSubmit(reason);
      notifySuccess(done);
      onDone();
    },
  });
  return (
    <FormDialog title={title} description={description} submitLabel={submitLabel} busyLabel="Sending…" danger={danger} form={form} onClose={onClose}>
      <ReasonField />
    </FormDialog>
  );
}

const TAKE = {
  suspend: { title: 'Suspend', text: 'They can no longer open the organization. Their role and portals are kept, so you can restore them later.', submit: 'Suspend member', danger: true, done: 'Suspension sent.' },
  restore: { title: 'Restore', text: 'They get back the role and the portals they had before.', submit: 'Restore access', danger: false, done: 'Restoring sent.' },
  remove: { title: 'Remove', text: 'They leave the organization. Their details and their history stay here.', submit: 'Remove member', danger: true, done: 'Removal sent.' },
};
export type Take = keyof typeof TAKE;

/** Suspends, restores or removes someone, with the reason. */
export function TakeDialog({ person, action, ...rest }: Done & Readonly<{ person: Person; action: Take }>) {
  const { org } = usePortal();
  const words = TAKE[action];
  return (
    <WhyDialog
      title={`${words.title} ${nameOf(person)}`}
      description={words.text}
      submitLabel={words.submit}
      danger={words.danger}
      done={words.done}
      onSubmit={(reason) => askChange(org.slug, { action, email: person.email, reason })}
      {...rest}
    />
  );
}

/** Takes back a change that still waits. */
export function CancelDialog({ change, ...rest }: Done & Readonly<{ change: Pick<Change, 'id' | 'email'> }>) {
  const { org } = usePortal();
  return (
    <WhyDialog
      title="Take back this change"
      description={`The access of ${change.email} stays as it is.`}
      submitLabel="Take it back"
      danger
      done="Change taken back."
      onSubmit={(reason) => cancelChange(org.slug, change.id, reason)}
      {...rest}
    />
  );
}

/** The organization's own roles someone holds. They are saved at once. */
export function RolesDialog({ person, onClose, onDone }: Done & Readonly<{ person: PersonDetail }>) {
  const { org } = usePortal();
  const all = useApi<Page>(allPath(org.slug, 'roles', 'name'));
  const form = useSchemaForm(memberRolesSchema, {
    defaultValues: { roles: person.roles!, reason: '' },
    onSubmit: async ({ roles, reason }) => {
      await saveMemberRoles(org.slug, person.email, roles, reason);
      notifySuccess('Custom roles saved.');
      onDone();
    },
  });
  const options = (all.data?.items ?? []).filter((r) => r.values.status !== 'archived').map((r) => ({ value: str(r.values.key), label: str(r.values.name) }));
  return (
    <FormDialog title={`Custom roles of ${nameOf(person)}`} description="What each role opens is set under Roles and permissions." form={form} onClose={onClose}>
      <FormAutocomplete multiple name="roles" label="Custom roles" options={options} hint={all.error?.message ?? 'Leave empty for none.'} />
      <ReasonField />
    </FormDialog>
  );
}

/** An owner limits an admin to some places of the organization, or lifts the limit. */
export function PlacesDialog({ person, onClose, onDone }: Done & Readonly<{ person: PersonDetail }>) {
  const { org } = usePortal();
  const all = useApi<Page>(allPath(org.slug, 'locations', 'name'));
  const form = useSchemaForm(memberPlacesSchema, {
    defaultValues: { places: placesOf(person), reason: '' },
    onSubmit: async ({ places, reason }) => {
      await saveMemberPlaces(org.slug, person.email, places, reason);
      notifySuccess('The places are saved.');
      onDone();
    },
  });
  const options = (all.data?.items ?? []).map((l) => ({ value: l.id, label: str(l.values.name) }));
  return (
    <FormDialog title={`Places of ${nameOf(person)}`} description="An admin who is limited sees and changes only the people, waiting lists and documents of these places, and of their cities." form={form} onClose={onClose}>
      <FormAutocomplete multiple name="places" label="Places" options={options} hint={all.error?.message ?? 'Leave empty to lift the limit.'} />
      <ReasonField />
    </FormDialog>
  );
}

/** The ids of the places somebody is limited to. */
export const placesOf = (person: PersonDetail): string[] => {
  const v = person.profile?.values.placeScope;
  return Array.isArray(v) ? v.filter((p): p is string => typeof p === 'string') : [];
};

/** A plain member asks for more portals; an owner or admin answers under Approvals. */
export function AskPortalsDialog({ onClose, onDone }: Done) {
  const { org } = usePortal();
  const form = useSchemaForm(askPortalsSchema, {
    defaultValues: { portals: [], reason: '' },
    onSubmit: async ({ portals, reason }) => {
      await askPortals(org.slug, portals, reason);
      notifySuccess('Request sent.');
      onDone();
    },
  });
  return (
    <FormDialog title="Ask for portals" description="An owner or admin answers. You see the request under Approvals." submitLabel="Send request" busyLabel="Sending…" form={form} onClose={onClose}>
      <PortalsField hint="The ones you cannot open today." without={org.portals} />
      <ReasonField hint="What you need them for." />
    </FormDialog>
  );
}

const CONTACT = ['name', 'phone', 'whatsapp', 'dateOfBirth', 'city', 'address', 'bio', 'photo'];
const WORK = ['jobTitle', 'department', 'location', 'joinedOn'];

/** Someone's details: the contact part, and for owners and admins also the work part. */
export function ProfileDialog({ person, onClose, onDone }: Done & Readonly<{ person: PersonDetail }>) {
  const { org } = usePortal();
  const work = person.can!.work;
  const all = useModule('member-profiles').fields;
  const fields = all.filter((f) => (work ? [...CONTACT, ...WORK] : CONTACT).includes(f.key));
  const profile = person.profile ?? null;
  const stored: RecordValues = profile ? profile.values : { name: person.name };
  const [schema] = useState(() => y.object({ reason: maybeReason() }).concat(recordSchema(work ? [...fields, all.find((f) => f.key === 'manager')!] : fields)));
  const form = useSchemaForm(schema, {
    defaultValues: { ...Object.fromEntries(fields.map((f) => [f.key, f.type === 'file' ? files(stored[f.key]) : str(stored[f.key])])), manager: str(stored.manager), reason: '' },
    onSubmit: async (values) => {
      const { reason, ...details } = values as RecordValues & { reason: string };
      await saveProfile(org.slug, person.email, details, profile?.version, reason);
      notifySuccess('Details saved.');
      onDone();
    },
  });
  return (
    <FormDialog title={`Details of ${nameOf(person)}`} form={form} onClose={onClose}>
      {fields.map((f) => <FormRecordInput key={f.key} field={f} module="member-profiles" link={profile?.refs?.[f.key]} />)}
      {work && <FormStaff name="manager" label="Manager (optional)" />}
      <ReasonField label="Reason (optional)" />
    </FormDialog>
  );
}
