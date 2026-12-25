/**
 * Categories: three levels, super categories at the top, categories under them and sub-categories under those. Add a
 * child with the + on a card; select a card to edit it or delete it with everything under it. An owner may lock one:
 * then nobody renames, hides or deletes it.
 */
import {
  ActionButton, Card, errorMessage, fileUrl, FormDialog, FormSwitch, FormText, KeyValues, notifyError, notifySuccess, SectionHeader, StatusChip, TreeEditor, useApi, usePortal, useSchemaForm, type PortalRecord, type TreeNode, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { allPath, bool, createCategory, deleteCategory, files, lockCategory, num, str, updateCategory, type CategoryLevel, type Page } from './api.ts';
import { Loading, Problem, ReadOnly, useManager } from './common.tsx';
import { PicturesField } from './forms.tsx';
import { IconField, IconOf } from './icons.tsx';
import { categorySchema, GALLERY_MAX } from './schemas.ts';

export const LEVEL_LABEL: Record<CategoryLevel, string> = { super: 'Super category', category: 'Category', sub: 'Sub-category' };
const CHILD: Record<CategoryLevel, CategoryLevel | null> = { super: 'category', category: 'sub', sub: null };
const levelOf = (r: PortalRecord | undefined): CategoryLevel | null => {
  const l = str(r?.values.level);
  return l === 'super' || l === 'category' || l === 'sub' ? l : null;
};

/** The tree's cards from the records: a card's parent is its `parent` ref. */
export function toNodes(items: PortalRecord[]): TreeNode[] {
  return items.map((r) => ({
    id: r.id,
    parentId: str(r.values.parent) || null,
    title: str(r.values.name),
    subtitle: LEVEL_LABEL[levelOf(r) ?? 'super'],
    badge: [!bool(r.values.active) && 'Hidden', bool(r.values.locked) && 'Locked'].filter(Boolean).join(' · ') || undefined,
    muted: !bool(r.values.active),
    order: num(r.values.sortOrder) ?? 0,
  }));
}

const LOCKED = 'This category is locked. An owner has to unlock it first.';

export function Categories({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const locks = session.user.admin || org.role === 'owner';
  const manager = useManager();
  const list = useApi<Page>(allPath(org.slug, 'categories', 'sortOrder'));
  const [selected, setSelected] = useState<string | null>(null);
  const [adding, setAdding] = useState<{ parent: PortalRecord | null; level: CategoryLevel } | null>(null);
  const [editing, setEditing] = useState<PortalRecord | null>(null);
  const [deleting, setDeleting] = useState<PortalRecord | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  if (list.loading && !list.data) return <Loading />;
  if (list.error && !list.data) return <Problem error={list.error} retry={list.reload} />;
  const items = list.data?.items ?? [];
  const byId = new Map(items.map((r) => [r.id, r]));
  const current = selected ? byId.get(selected) : undefined;
  const under = (id: string): number => items.filter((r) => str(r.values.parent) === id).reduce((n, r) => n + 1 + under(r.id), 0);

  const add = (parentId: string | null) => {
    setNotice(null);
    if (parentId === null) return setAdding({ parent: null, level: 'super' });
    const parent = byId.get(parentId);
    const level = CHILD[levelOf(parent) ?? 'sub'];
    if (!parent || !level) return setNotice('A sub-category is the last level: it cannot have children.');
    setAdding({ parent, level });
  };
  const lock = async (r: PortalRecord, on: boolean) => {
    try {
      await lockCategory(org.slug, r, on);
      notifySuccess(on ? 'Category locked.' : 'Category unlocked.');
      list.reload();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  const done = (r: PortalRecord) => {
    setAdding(null);
    setEditing(null);
    setSelected(r.id);
    list.reload();
  };

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="How the organization groups what it offers: super categories, categories and sub-categories." />
      {!manager && <ReadOnly />}
      {notice && <Alert severity="info" onClose={() => setNotice(null)}>{notice}</Alert>}
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={2} sx={{ alignItems: { xs: 'stretch', md: 'flex-start' } }}>
        <Card title="Tree">
          <TreeEditor
            nodes={toNodes(items)}
            selected={selected}
            onSelect={(n) => setSelected(n.id)}
            onAdd={manager ? add : undefined}
            empty="No categories yet. Add a super category to start."
          />
        </Card>
        {current && (
          <Card
            title={str(current.values.name)}
            action={manager && (
              <Stack direction="row" spacing={1}>
                {locks && <Button size="small" color="inherit" onClick={() => void lock(current, !bool(current.values.locked))}>{bool(current.values.locked) ? 'Unlock' : 'Lock'}</Button>}
                <Button size="small" color="inherit" onClick={() => setEditing(current)}>Edit</Button>
                <ActionButton label="Delete" variant="text" onClick={() => setDeleting(current)} disabledReason={bool(current.values.locked) ? LOCKED : null} />
              </Stack>
            )}
          >
            <Stack spacing={1}>
              <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                <IconOf name={str(current.values.icon)} />
                <StatusChip label={LEVEL_LABEL[levelOf(current) ?? 'super']} tone="info" />
                {!bool(current.values.active) && <StatusChip label="Hidden" />}
                {bool(current.values.locked) && <StatusChip label="Locked" tone="warn" />}
              </Stack>
              <KeyValues items={[
                ['Slug', str(current.values.slug)],
                ['Parent', (current.refs?.parent?.title ?? str(byId.get(str(current.values.parent))?.values.name)) || '—'],
                ['Order', String(num(current.values.sortOrder) ?? 0)],
                ['Under it', String(under(current.id))],
              ]} />
              {str(current.values.description) && <Typography variant="body2">{str(current.values.description)}</Typography>}
              {files(current.values.image)[0] && <img src={fileUrl(org.slug, files(current.values.image)[0]!.id)} alt={str(current.values.name)} style={{ maxWidth: 160, borderRadius: 8 }} />}
              {files(current.values.gallery).length > 0 && (
                <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }} role="group" aria-label="Gallery">
                  {files(current.values.gallery).map((f) => <img key={f.id} src={fileUrl(org.slug, f.id)} alt={f.name} width={72} height={72} style={{ objectFit: 'cover', borderRadius: 8 }} />)}
                </Stack>
              )}
            </Stack>
          </Card>
        )}
      </Stack>
      {adding && <CategoryDialog level={adding.level} parent={adding.parent} category={null} onClose={() => setAdding(null)} onDone={done} />}
      {editing && <CategoryDialog level={levelOf(editing) ?? 'super'} parent={byId.get(str(editing.values.parent)) ?? null} category={editing} onClose={() => setEditing(null)} onDone={done} />}
      {deleting && (
        <FormDialog
          title="Delete category"
          description={under(deleting.id) > 0
            ? `Delete “${str(deleting.values.name)}” and the ${under(deleting.id)} under it? This cannot be undone.`
            : `Delete “${str(deleting.values.name)}”? This cannot be undone.`}
          submitLabel="Delete"
          busyLabel="Deleting…"
          danger
          onClose={() => setDeleting(null)}
          onSubmit={async () => {
            await deleteCategory(org.slug, deleting);
            setDeleting(null);
            setSelected(null);
            list.reload();
          }}
        >
          <span />
        </FormDialog>
      )}
    </Stack>
  );
}

export function CategoryDialog({ level, parent, category, onClose, onDone }: Readonly<{
  level: CategoryLevel;
  parent: PortalRecord | null;
  category: PortalRecord | null;
  onClose: () => void;
  onDone: (r: PortalRecord) => void;
}>) {
  const { org } = usePortal();
  const v = category?.values ?? {};
  const form = useSchemaForm(categorySchema, {
    defaultValues: {
      name: str(v.name), description: str(v.description), icon: str(v.icon), iconDark: str(v.iconDark), sortOrder: String(num(v.sortOrder) ?? 0),
      active: category ? bool(v.active) : true, image: files(v.image), gallery: files(v.gallery),
    },
    onSubmit: async ({ image, ...rest }) => {
      const values = { ...rest, image: image[0] ?? null };
      onDone(category ? await updateCategory(org.slug, category, values) : await createCategory(org.slug, { ...values, level, parent: parent?.id ?? null }));
    },
  });
  const locked = bool(v.locked);
  const [uploading, setUploading] = useState(false);
  const what = LEVEL_LABEL[level].toLowerCase();

  return (
    <FormDialog
      title={category ? `Edit ${what}` : `New ${what}`}
      description={parent ? `Under ${str(parent.values.name)}` : undefined}
      submitLabel={category ? 'Save' : 'Add'}
      disabled={uploading}
      form={form}
      onClose={onClose}
    >
      {locked && <Alert severity="info">This category is locked: its name and whether it is shown stay as they are.</Alert>}
      <FormText name="name" label="Name" disabled={locked} />
      <MoreFields title={t('Icons and pictures')} defaultExpanded={Boolean(category && (v.icon || v.image || v.gallery))}>
        <Stack spacing={2}>
          <IconField name="icon" label="Icon" help="Type to find one, or paste the address of an image." />
          <IconField name="iconDark" label="Icon on dark" help="Left empty, the same icon is used." />
          <PicturesField name="image" label="Image" module="categories" onBusy={setUploading} />
          <PicturesField name="gallery" label="Gallery" module="categories" upTo={GALLERY_MAX} onBusy={setUploading} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="description" label="Description" multiline minRows={2} />
          <FormText name="sortOrder" label="Order" slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
          <FormSwitch name="active" label="Shown to members" disabled={locked} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
