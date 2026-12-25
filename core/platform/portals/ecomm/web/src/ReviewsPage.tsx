/** The Reviews section: what customers say, shown only after someone checked it, with the shop's answer. */
import { Card, Empty, formatDate, FormDialog, FormRecordInput, FormSelect, FormSwitch, FormText, listQuery, moduleApi, notifySuccess, request, rules, SectionHeader, StatusChip, UrlTabs, useApi, useConfirm, useDebounced, usePortal, useSchemaForm, withQuery, y, type PortalRecord, type RecordPage, MoreFields, t } from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Rating from '@mui/material/Rating';
import Stack from '@mui/material/Stack';
import TablePagination from '@mui/material/TablePagination';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { num, text, yes } from './api.ts';
import { act, AskDialog, ChoiceChip, Field, Loaded, RecordLink, useShop } from './common.tsx';

const VIEWS = [{ value: 'pending', label: 'To check' }, { value: 'published', label: 'Shown' }, { value: 'hidden', label: 'Hidden' }, { value: 'all', label: 'All' }];
const PAGE = 25;

function Review({ review, onChanged }: Readonly<{ review: PortalRecord; onChanged: () => void }>) {
  const { api, manager } = useShop();
  const confirm = useConfirm();
  const [replying, setReplying] = useState(false);
  const url = `${api}/reviews/${review.id}`;
  const status = text(review, 'status');
  const reply = text(review, 'reply');
  const product = review.refs?.product;
  const move = async (to: string, done: string) => {
    if (await act(() => request(url, { method: 'POST', body: { status: to } }), done)) onChanged();
  };
  const remove = async () => {
    if (!await confirm({ title: 'Delete this review?', message: 'It cannot be brought back. Hide it instead to keep it.', confirmLabel: 'Delete', destructive: true })) return;
    if (await act(() => request(url, { method: 'DELETE' }), 'The review was deleted.')) onChanged();
  };
  return (
    <Card>
      <Stack spacing={1} role="group" aria-label={`Review by ${text(review, 'reviewer')}`}>
        <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
          <Rating value={num(review, 'rating')} readOnly size="small" />
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{text(review, 'reviewer')}</Typography>
          {yes(review, 'verified') && <StatusChip label="Bought it" tone="good" />}
          <ChoiceChip module="reviews" field="status" value={status} />
          <Typography variant="caption" color="text.secondary">{formatDate(review.createdAt.slice(0, 10))}</Typography>
          {product && <RecordLink section="products" id={product.id}>{product.title ?? 'The product'}</RecordLink>}
        </Stack>
        <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{text(review, 'comment') || 'No words, only stars.'}</Typography>
        {reply && <Box sx={{ borderLeft: 2, borderColor: 'divider', pl: 1.25 }}><Typography variant="caption" color="text.secondary">The shop’s answer</Typography><Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{reply}</Typography></Box>}
        <Stack direction="row" spacing={1}>
          {status !== 'published' && <Button color="inherit" variant="outlined" size="small" onClick={() => void move('published', 'The review is shown.')}>Show</Button>}
          {status !== 'hidden' && <Button color="inherit" variant="outlined" size="small" onClick={() => void move('hidden', 'The review is hidden.')}>Hide</Button>}
          <Button color="inherit" size="small" onClick={() => setReplying(true)}>{reply ? 'Change the answer' : 'Answer'}</Button>
          {manager && <Button color="error" size="small" onClick={() => void remove()}>Delete</Button>}
        </Stack>
      </Stack>
      {replying && (
        <AskDialog title="Answer the review" submitLabel="Save the answer" asks={[{ key: 'reply', label: 'Answer', kind: 'long', help: 'Shown under the review. Leave it empty to take the answer away.' }]} start={{ reply }}
          onClose={() => setReplying(false)}
          onSubmit={async (values) => {
            await request(url, { method: 'POST', body: values });
            notifySuccess('The answer was saved.');
            onChanged();
          }} />
      )}
    </Card>
  );
}

function ReviewList({ status, search, changes, onChanged }: Readonly<{ status: string; search: string; changes: number; onChanged: () => void }>) {
  const { org } = useShop();
  const [page, setPage] = useState(1);
  // `changes` makes a new address after every change, so the list loads again.
  const state = useApi<RecordPage>(withQuery(moduleApi(org, 'reviews'), `${listQuery({ q: search, filters: { status: status === 'all' ? '' : status }, page, pageSize: PAGE, sort: { field: 'createdAt', dir: 'desc' } })}&_=${changes}`));
  return (
    <Loaded state={state}>
      {({ items, total }) => (
        <Stack spacing={1} sx={{ pt: 1 }}>
          {items.length === 0 && <Empty>{status === 'pending' ? 'Nothing to check.' : 'No reviews here.'}</Empty>}
          {items.map((r) => <Review key={r.id} review={r} onChanged={onChanged} />)}
          {total > PAGE && <TablePagination component="div" count={total} page={page - 1} rowsPerPage={PAGE} rowsPerPageOptions={[PAGE]} onPageChange={(_, next) => setPage(next + 1)} />}
        </Stack>
      )}
    </Loaded>
  );
}

const reviewSchema = y.object({
  product: rules.text().required('Choose a product.'), reviewer: rules.text().required('Enter a name.'), email: rules.email(), rating: y.string().defined(), comment: rules.text(5000), show: y.boolean().defined(),
});

/** A review that came another way: by email, at the counter, from a marketplace. */
function AddReview({ onSaved, onClose }: Readonly<{ onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const product = usePortal().definition.modules.find((m) => m.id === 'reviews')!.fields.find((f) => f.key === 'product')!;
  const form = useSchemaForm(reviewSchema, {
    defaultValues: { product: '', reviewer: '', email: '', rating: '5', comment: '', show: false },
    onSubmit: async (values) => {
      await request(`${api}/reviews`, { method: 'POST', body: { ...values, rating: Number(values.rating) } });
      notifySuccess('The review was added.');
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title="Add a review" submitLabel="Add the review" form={form} onClose={onClose}>
      <FormRecordInput field={{ ...product, required: true }} />
      <FormText name="reviewer" label="Customer’s name" size="small" required />
      <FormSelect name="rating" label="Rating" size="small" options={['5', '4', '3', '2', '1'].map((n) => ({ value: n, label: `${n} of 5` }))} />
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="email" label="Email" size="small" type="email" hint="With an order of this product it is marked as bought." />
          <FormText name="comment" label="What they say" size="small" multiline minRows={2} />
          <FormSwitch name="show" label="Show it at once" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

export function ReviewsPage({ title }: Readonly<{ title: string }>) {
  const module = usePortal().definition.modules.find((m) => m.id === 'reviews')!;
  const [typed, setTyped] = useState('');
  const [changes, setChanges] = useState(0);
  const [adding, setAdding] = useState(false);
  const search = useDebounced(typed, 300);
  const changed = () => setChanges((n) => n + 1);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description={module.description} actions={<Button variant="contained" color="inherit" startIcon={<Add />} onClick={() => setAdding(true)}>Add a review</Button>} />
      <Box sx={{ maxWidth: 360 }}><Field label="Search reviews" value={typed} onChange={setTyped} /></Box>
      <UrlTabs label="Reviews" items={VIEWS}>{(status) => <ReviewList key={`${status}/${search}`} status={status} search={search} changes={changes} onChanged={changed} />}</UrlTabs>
      {adding && <AddReview onSaved={changed} onClose={() => setAdding(false)} />}
    </Stack>
  );
}
