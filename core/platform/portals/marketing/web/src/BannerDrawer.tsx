/** One banner: how it looks, where it is used, and the way from it to a post, a tracked link and a QR code. */
import { DetailDrawer, fileUrl, formatDateTime, KeyValues, notifySuccess, PanelSection, useApi, usePortal, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { str } from './api.ts';
import { Loading, Problem, Status, useModule, useRun } from './common.tsx';
import { LinkDialog, QrDialog } from './Links.tsx';
import { bannerPath, type BannerDetail } from './media/api.ts';
import { UsedIn } from './media/MediaDrawer.tsx';
import { Composer } from './planner/Composer.tsx';
import { plannerPath, type Planner } from './planner/api.ts';
import { SIZES } from './schemas.ts';

export function BannerDrawer({ id, onClose, onEdit }: Readonly<{ id: string; onClose: () => void; onEdit: (banner: PortalRecord) => void }>) {
  const { org } = usePortal();
  const info = useApi<BannerDetail>(bannerPath(org.slug, id));
  const [making, setMaking] = useState<'post' | 'link' | null>(null);
  const [made, setMade] = useState('');
  const [, run] = useRun();
  const looks = useModule('banners').fields.find((f) => f.key === 'style')!.options!;
  const d = info.data;
  if (!d) return <DetailDrawer open onClose={onClose} title="Banner">{info.error ? <Problem error={info.error} retry={info.reload} /> : <Loading />}</DetailDrawer>;
  const v = d.banner.values;
  const size = SIZES[str(v.size)]!;
  const about = { name: str(v.name), words: str(v.headline), campaign: str(v.campaign) };
  const image = v.image as unknown as { id: string } | null;
  const done = () => {
    setMaking(null);
    info.reload();
  };
  return (
    <DetailDrawer open onClose={onClose} title={about.name} subtitle={`${size.label} ${size.width}×${size.height}`} footer={<Button onClick={() => onEdit(d.banner)}>Edit</Button>}>
      {image && <Box component="img" src={fileUrl(org.slug, image.id)} alt={about.words} sx={{ display: 'block', maxWidth: '100%', maxHeight: 320, mx: 'auto' }} />}
      {d.address ? (
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', my: 1.5 }}>
          <Button variant="contained" onClick={() => setMaking('post')}>Write a post</Button>
          <Button variant="outlined" onClick={() => setMaking('link')}>Make a tracked link</Button>
          <Button onClick={() => void run(() => navigator.clipboard.writeText(d.address!), 'Public address copied.')}>Copy public address</Button>
        </Stack>
      ) : <Typography sx={{ my: 1.5 }}>This banner has no picture yet. Open it with Edit and save it to make one.</Typography>}
      <PanelSection title="About it">
        <KeyValues items={[['Status', <Status key="status" value={v.status} />], ['Look', looks.find((l) => l.value === v.style)!.label], ['Headline', about.words], ['Button text', str(v.ctaText) || null], ['Made', `${formatDateTime(d.banner.createdAt)}, ${d.banner.createdBy}`]]} />
      </PanelSection>
      <UsedIn places={d.usedIn} none="No post, link or campaign uses it yet." />
      {making === 'post' && <NewPost start={{ title: about.name, media: d.address!, alt: about.words, campaign: about.campaign }} onClose={() => setMaking(null)} onDone={() => { notifySuccess('The post is under Social posts.'); done(); }} />}
      {making === 'link' && (
        <LinkDialog start={{ label: about.name, campaign: about.campaign, previewTitle: about.words, previewImage: d.address }} onClose={() => setMaking(null)} onDone={(address) => { setMade(address); done(); }} />
      )}
      {made && <QrDialog address={made} name={about.name} onClose={() => setMade('')} />}
    </DetailDrawer>
  );
}

/** The planner's composer, which needs the planner's settings first. */
function NewPost(props: Readonly<Omit<Parameters<typeof Composer>[0], 'planner'>>) {
  const { org } = usePortal();
  const planner = useApi<Planner>(plannerPath(org.slug));
  if (planner.data) return <Composer planner={planner.data} {...props} />;
  return planner.error ? <Problem error={planner.error} retry={planner.reload} /> : <Loading />;
}
