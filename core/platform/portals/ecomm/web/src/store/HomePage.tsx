/** The first page of the shop, the products saved for later, and the shop's own texts. */
import { formatDate, t, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useParams } from 'react-router-dom';
import { Greeting } from './Occasion.tsx';
import { useStore, type HomeRow, type Listing, type ShownSection } from './api.ts';
import { useTitle } from './head.ts';
import { Cards, Nothing, Prose, Shown, Title, To, With } from './parts.tsx';
import { Groups, Hidden, ProductRow, Sections } from './Sections.tsx';

/** The page of a shop that arranged nothing: its name, categories and the products it has. */
function Usual({ rows }: Readonly<{ rows: readonly HomeRow[] }>) {
  const { facts } = useStore();
  const top = facts.categories.filter((c) => !c.parent);
  return (
    <>
      <Title text={facts.tagline}>{facts.name}</Title>
      {top.length > 0 && <Groups groups={top} label={t('Categories')} of="category" />}
      {rows.length > 0 ? rows.map((r) => <ProductRow key={r.title} {...r} />) : <Typography color="text.secondary">{t('New products are on their way.')}</Typography>}
    </>
  );
}

export function HomePage() {
  const { api, facts, friend, account } = useStore();
  const state = useApi<{ rows: HomeRow[]; sections: ShownSection[] }>(`${api}/home`);
  useTitle('');
  return (
    <Stack spacing={4}>
      <Greeting />
      {facts.referralsOn && friend && !account && <Alert severity="info"><With text={t('A friend sent you here. {{it}} before your first order, so that they are thanked for it.')} it={<To to="/account">{t('Sign in')}</To>} /></Alert>}
      <Shown state={state}>{({ rows, sections }) => (sections.length > 0 ? <><Hidden>{facts.name}</Hidden><Sections of={sections} /></> : <Usual rows={rows} />)}</Shown>
    </Stack>
  );
}

export function SavedPage() {
  const { api, saved, account, asking, facts } = useStore();
  const state = useApi<Listing>(saved.length > 0 ? `${api}/products?${new URLSearchParams({ slugs: saved.join(',') }).toString()}` : null);
  useTitle(t('Saved products'), { hidden: true });
  if (!saved.length) return <Nothing title={t('Saved products')} text={account ? t('Nothing is saved yet. Press the heart on a product to keep it here.') : t('Nothing is saved yet. Press the heart on a product to keep it here, on this device.')} />;
  return (
    <Stack spacing={2}>
      <Title text={account ? t('Kept in your account, on every device.') : t('Kept on this device.')}>{t('Saved products')}</Title>
      {facts.accountsOn && !account && !asking && <Typography variant="body2"><With text={t('{{it}} to have them on your other devices too.')} it={<To to="/account?next=/saved">{t('Sign in')}</To>} /></Typography>}
      <Shown state={state}>
        {({ items }) => (
          <>
            <Cards products={items.filter((p) => saved.includes(p.slug))} label={t('Saved products')} />
            {saved.some((slug) => !items.some((p) => p.slug === slug)) && <Typography variant="body2" color="text.secondary">{t('Some saved products are no longer in the shop.')}</Typography>}
          </>
        )}
      </Shown>
    </Stack>
  );
}

type Text = { title: string; content: string | null; updatedAt: string };

function TextBody({ page }: Readonly<{ page: Text }>) {
  useTitle(page.title);
  return (
    <Stack component="article" spacing={2} sx={{ maxWidth: 760 }}>
      <Title>{page.title}</Title>
      <Prose text={page.content} />
      <Typography variant="caption" color="text.secondary">{t('Last changed {{value}}', { value: formatDate(page.updatedAt.slice(0, 10)) })}</Typography>
    </Stack>
  );
}

export function TextPage() {
  const { api } = useStore();
  const state = useApi<Text>(`${api}/pages/${encodeURIComponent(useParams().slug!)}`);
  return <Shown state={state}>{(page) => <TextBody page={page} />}</Shown>;
}
