/** A seller's own page on the shop: who they are, their rating and everything of theirs on sale. */
import { t, useApi } from '@dashapp/platform-ui';
import Avatar from '@mui/material/Avatar';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useParams } from 'react-router-dom';
import { useStore, type SellerPage } from './api.ts';
import { useTitle } from './head.ts';
import { Cards, Shown, Stars, Title } from './parts.tsx';

function About({ seller }: Readonly<{ seller: SellerPage }>) {
  useTitle(seller.name, { text: seller.about, at: `/sellers/${seller.slug}` });
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
        {seller.logo && <Avatar src={seller.logo} alt={t('Logo of {{name}}', { name: seller.name })} variant="rounded" sx={{ width: 72, height: 72 }} />}
        <Stack spacing={0.5}>
          <Title>{seller.name}</Title>
          <Stars rating={seller.rating} count={seller.reviewCount} />
          <Typography variant="body2" color="text.secondary">{t('Selling here since {{since}}', { since: seller.since })}</Typography>
        </Stack>
      </Stack>
      {seller.about && <Typography sx={{ whiteSpace: 'pre-line' }}>{seller.about}</Typography>}
      {seller.website && <Link href={seller.website} target="_blank" rel="noopener noreferrer">{seller.website}</Link>}
      {seller.products.length ? <Cards products={seller.products} label={t('Products of {{name}}', { name: seller.name })} /> : <Typography>{t('Nothing of this seller is on sale now.')}</Typography>}
    </Stack>
  );
}

export function SellerShopPage() {
  const { api } = useStore();
  const { slug = '' } = useParams();
  const state = useApi<SellerPage>(`${api}/sellers/${encodeURIComponent(slug)}`);
  return <Shown state={state}>{(seller) => <About seller={seller} />}</Shown>;
}
