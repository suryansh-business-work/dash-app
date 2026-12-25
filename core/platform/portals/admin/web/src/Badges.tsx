/**
 * Badges: what members earn, and what earns each one (given by an admin, a completed profile, days as a member,
 * records created, a role, or activity in a category). Each condition asks only for what it needs. Owners and admins
 * give a badge by hand here; the ones with a rule are given by themselves, or at once with "Check now".
 */
import {
  Card, errorMessage, fileUrl, FormDialog, FormSelect, FormStaff, FormSwitch, FormText, notifyError, notifySuccess, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, type PortalRecord, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { allPath, bool, checkBadges, createRecord, deleteRecord, files, giveBadge, num, str, updateRecord, type Page } from './api.ts';
import { Empty, Loading, Problem, ReadOnly, useManager } from './common.tsx';
import { PicturesField, ReasonField } from './forms.tsx';
import { badgeSchema, CONDITIONS, giveSchema } from './schemas.ts';

/** "Days as a member: 365". */
export function ruleText(v: PortalRecord['values'], names: { role?: string | null; category?: string | null } = {}): string {
  const c = CONDITIONS[str(v.condition)];
  if (!c) return str(v.condition);
  const parts = [c.label];
  if (c.needs === 'role' && names.role) parts.push(names.role);
  if (c.needs === 'category' && names.category) parts.push(names.category);
  if (c.threshold && num(v.threshold) !== null) parts.push(`${num(v.threshold)} ${c.threshold.toLowerCase()}`);
  return parts.join(': ');
}

export function Badges({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const badges = useApi<Page>(allPath(org.slug, 'badges', 'title'));
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [deleting, setDeleting] = useState<PortalRecord | null>(null);
  const [giving, setGiving] = useState(false);
  const [looking, setLooking] = useState(false);
  const look = async () => {
    setLooking(true);
    try {
      const { given } = await checkBadges(org.slug);
      notifySuccess(given === 0 ? 'Nobody earned a new badge.' : `Badges given: ${given}.`);
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setLooking(false);
    }
  };

  if (badges.loading && !badges.data) return <Loading />;
  if (badges.error && !badges.data) return <Problem error={badges.error} retry={badges.reload} />;
  const items = badges.data?.items ?? [];

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Badges members earn, and the rule that gives each one."
        actions={manager && (
          <Stack direction="row" spacing={1}>
            <Button color="inherit" disabled={looking} onClick={() => void look()}>Check now</Button>
            <Button variant="outlined" color="inherit" onClick={() => setGiving(true)}>Give a badge</Button>
            <Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New badge</Button>
          </Stack>
        )}
      />
      {!manager && <ReadOnly />}
      {items.length === 0 ? <Card><Empty>No badges yet.</Empty></Card> : (
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: 'repeat(2, 1fr)', lg: 'repeat(3, 1fr)' } }}>
          {items.map((b) => {
            const image = files(b.values.image)[0];
            return (
              <Card
                key={b.id}
                title={str(b.values.title)}
                action={manager && (
                  <Stack direction="row" spacing={0.5}>
                    <Button size="small" color="inherit" onClick={() => setEditing(b)} aria-label={`Edit ${str(b.values.title)}`}>Edit</Button>
                    <Button size="small" color="error" onClick={() => setDeleting(b)} aria-label={`Delete ${str(b.values.title)}`}>Delete</Button>
                  </Stack>
                )}
              >
                <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
                  {image && <img src={fileUrl(org.slug, image.id)} alt="" width={56} height={56} style={{ objectFit: 'cover', borderRadius: 12 }} />}
                  <Stack spacing={0.5}>
                    <Typography variant="body2">{ruleText(b.values, { role: b.refs?.role?.title, category: b.refs?.category?.title })}</Typography>
                    {str(b.values.description) && <Typography variant="caption" color="text.secondary">{str(b.values.description)}</Typography>}
                    {!bool(b.values.active) && <StatusChip label="Off" />}
                  </Stack>
                </Stack>
              </Card>
            );
          })}
        </Box>
      )}
      {editing && (
        <BadgeDialog
          badge={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            badges.reload();
          }}
        />
      )}
      {giving && <GiveDialog badges={items.filter((b) => bool(b.values.active))} onClose={() => setGiving(false)} />}
      {deleting && (
        <FormDialog
          title="Delete badge"
          description={`Delete “${str(deleting.values.title)}”? Members stop earning it.`}
          submitLabel="Delete"
          busyLabel="Deleting…"
          danger
          onClose={() => setDeleting(null)}
          onSubmit={async () => {
            await deleteRecord(org.slug, 'badges', deleting);
            setDeleting(null);
            badges.reload();
          }}
        >
          <span />
        </FormDialog>
      )}
    </Stack>
  );
}

/** Gives a badge by hand, with the reason. Nobody gives one to themselves. */
function GiveDialog({ badges, onClose }: Readonly<{ badges: PortalRecord[]; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(giveSchema, {
    defaultValues: { badge: '', email: '', reason: '' },
    onSubmit: async (give) => {
      await giveBadge(org.slug, give);
      notifySuccess('Badge given.');
      onClose();
    },
  });
  return (
    <FormDialog title="Give a badge" submitLabel="Give badge" busyLabel="Giving…" form={form} onClose={onClose}>
      <FormSelect name="badge" label="Badge" options={optionsOf(badges, 'title')} />
      <FormStaff name="email" label="Who gets it" />
      <ReasonField hint="They see it next to the badge." />
    </FormDialog>
  );
}

const optionsOf = (items: PortalRecord[] | undefined, title: string) => (items ?? []).map((r) => ({ value: r.id, label: str(r.values[title]) }));

export function BadgeDialog({ badge, onClose, onDone }: Readonly<{ badge: PortalRecord | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const roles = useApi<Page>(allPath(org.slug, 'roles', 'name'));
  const categories = useApi<Page>(allPath(org.slug, 'categories', 'name'));
  const v = badge?.values ?? {};
  const form = useSchemaForm(badgeSchema, {
    defaultValues: {
      title: str(v.title), description: str(v.description), condition: str(v.condition) || 'manual', threshold: String(num(v.threshold) ?? ''),
      role: str(v.role), category: str(v.category), active: badge ? bool(v.active) : true, image: files(v.image),
    },
    onSubmit: async ({ image, ...rest }) => {
      const values = { ...rest, image: image[0] ?? null };
      if (badge) await updateRecord(org.slug, 'badges', badge, values);
      else await createRecord(org.slug, 'badges', values);
      onDone();
    },
  });
  const [uploading, setUploading] = useState(false);
  const rule = CONDITIONS[form.watch('condition')];
  return (
    <FormDialog title={badge ? 'Edit badge' : 'New badge'} submitLabel={badge ? 'Save' : 'Add badge'} disabled={uploading} form={form} onClose={onClose}>
      <FormText name="title" label="Title" />
      <FormSelect name="condition" label="Earned by" options={Object.entries(CONDITIONS).map(([value, c]) => ({ value, label: c.label }))} />
      {rule?.threshold && <FormText name="threshold" label={rule.threshold} slotProps={{ htmlInput: { inputMode: 'numeric' } }} />}
      {rule?.needs === 'role' && <FormSelect name="role" label="Role" options={optionsOf(roles.data?.items, 'name')} />}
      {rule?.needs === 'category' && <FormSelect name="category" label="Category" options={optionsOf(categories.data?.items, 'name')} />}
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="description" label="Description" multiline minRows={2} />
          <FormSwitch name="active" label="Members can earn it" />
          <PicturesField name="image" label="Image" module="badges" onBusy={setUploading} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
