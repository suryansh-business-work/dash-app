/** The comments under a learning on the public help page, and taking a bad one off with a reason. */
import { formatDateTime, FormDialog, FormText, notifySuccess, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { commentsPath, removeComment, type LearningComment } from './api.ts';
import { Empty, Loading, Problem } from './common.tsx';
import { whySchema } from './schemas.ts';

export function LearningComments({ learning, onChanged }: Readonly<{ learning: string; onChanged: () => void }>) {
  const { org } = usePortal();
  const loaded = useApi<{ items: LearningComment[] }>(commentsPath(org.slug, learning));
  const [removing, setRemoving] = useState<LearningComment | null>(null);
  if (!loaded.data) return loaded.error && !loaded.loading ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />;
  return (
    <Stack spacing={1}>
      <Typography variant="subtitle2">Comments</Typography>
      {loaded.data.items.length === 0 && <Empty>No comments.</Empty>}
      {loaded.data.items.map((c) => (
        <Stack key={c.id} direction="row" spacing={1} sx={{ alignItems: 'flex-start', justifyContent: 'space-between' }}>
          <Stack sx={{ minWidth: 0 }}>
            <Typography variant="caption" color="text.secondary">{c.author} · {formatDateTime(c.at)}</Typography>
            <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{c.text}</Typography>
          </Stack>
          <Button size="small" color="error" aria-label={`Remove the comment of ${c.author}`} onClick={() => setRemoving(c)}>Remove</Button>
        </Stack>
      ))}
      {removing && (
        <RemoveDialog
          comment={removing}
          onClose={() => setRemoving(null)}
          onSubmit={async (reason) => {
            await removeComment(org.slug, learning, removing.id, reason);
            setRemoving(null);
            notifySuccess('The comment is removed.');
            loaded.reload();
            onChanged();
          }}
        />
      )}
    </Stack>
  );
}

function RemoveDialog({ comment, onClose, onSubmit }: Readonly<{ comment: LearningComment; onClose: () => void; onSubmit: (reason: string) => Promise<void> }>) {
  const form = useSchemaForm(whySchema, { defaultValues: { reason: '' }, onSubmit: ({ reason }) => onSubmit(reason) });
  return (
    <FormDialog form={form} title={`Remove the comment of ${comment.author}?`} description="Nobody sees it on the help page any more." submitLabel="Remove" onClose={onClose}>
      <FormText name="reason" label="Reason" size="small" multiline minRows={2} hint="Only your team keeps it." />
    </FormDialog>
  );
}
