/** Tags, a list and the campaign flag of many leads at once: from the audience and from the lead list. */
import { FormDialog, FormSelect, FormText, useSchemaForm } from '@dashapp/platform-ui';
import { bulkEditSchema } from '../../schemas.ts';
import type { AudienceList, BulkEdit } from './api.ts';

export const changedText = (r: { changed: number; failed: number }) => `Changed ${r.changed} leads.${r.failed ? ` ${r.failed} could not be changed.` : ''}`;

export function BulkEditDialog({ lists, onClose, onSubmit }: Readonly<{ lists: AudienceList[]; onClose: () => void; onSubmit: (e: BulkEdit) => Promise<void> }>) {
  const form = useSchemaForm(bulkEditSchema, {
    defaultValues: { addTags: '', removeTags: '', list: '', campaign: '' },
    onSubmit: ({ list, ...edit }) => onSubmit({ ...edit, addLists: list ? [list] : [] }),
  });
  return (
    <FormDialog title="Edit leads" description="Empty boxes change nothing." submitLabel="Apply" form={form} onClose={onClose}>
      <FormText name="addTags" label="Add tags" hint="Separate tags with commas." />
      <FormText name="removeTags" label="Remove tags" />
      <FormSelect name="list" label="Add to list" none="No list" options={lists.filter((l) => l.kind === 'manual').map((l) => ({ value: l.id, label: l.name }))} />
      <FormSelect name="campaign" label="Campaigns" none="No change" options={[{ value: 'exclude', label: 'Leave out of campaigns' }, { value: 'include', label: 'Include in campaigns again' }]} />
    </FormDialog>
  );
}
