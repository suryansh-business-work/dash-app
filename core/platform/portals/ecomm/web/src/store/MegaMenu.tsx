/** The main categories in a row. One with more inside opens a panel: what is in it, and the shop's collections. */
import { t } from '@dashapp/platform-ui';
import ExpandMore from '@mui/icons-material/ExpandMore';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { listOf, useStore, type Category } from './api.ts';
import { leading, Picture, To } from './parts.tsx';

const LIST = { listStyle: 'none', m: 0, p: 0 };
const MOST = { menu: 8, collections: 8 };

function Panel({ category, inside }: Readonly<{ category: Category; inside: (parent: string) => Category[] }>) {
  const { collections } = useStore().facts;
  const link = (c: Category) => <To to={listOf('category', c.slug)}>{c.name}</To>;
  return (
    <Paper role="region" aria-label={category.name} elevation={6} sx={{ position: 'absolute', zIndex: 10, top: '100%', left: 16, right: 16, p: 3, maxHeight: '70vh', overflow: 'auto' }}>
      <Box sx={{ display: 'grid', gap: 3, gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))' }}>
        {inside(category.id).map((c) => (
          <Box key={c.id}>
            <Typography component="h2" variant="subtitle1" sx={{ fontWeight: 600 }}>{link(c)}</Typography>
            <Box component="ul" sx={LIST}>{inside(c.id).map((below) => <Box component="li" key={below.id} sx={{ py: 0.5 }}>{link(below)}</Box>)}</Box>
          </Box>
        ))}
        {collections.length > 0 && (
          <Box>
            <Typography component="h2" variant="subtitle1" sx={{ fontWeight: 600 }}>{t('Collections')}</Typography>
            <Box component="ul" sx={LIST}>{collections.slice(0, MOST.collections).map((g) => <Box component="li" key={g.slug} sx={{ py: 0.5 }}><To to={listOf('collection', g.slug)}>{g.name}</To></Box>)}</Box>
          </Box>
        )}
        {category.image && <Picture id={category.image} />}
      </Box>
      <Button component={RouterLink} to={listOf('category', category.slug)} variant="outlined" sx={{ mt: 2 }}>{t('Everything in {{name}}', { name: category.name })}</Button>
    </Paper>
  );
}

export function MegaMenu() {
  const { categories, links: { header } } = useStore().facts;
  const [open, setOpen] = useState<string | null>(null);
  const nav = useRef<HTMLElement>(null);
  const menu = categories.filter((c) => c.menu).slice(0, MOST.menu);
  const inside = (parent: string) => categories.filter((c) => c.parent === parent);
  const shown = menu.find((c) => c.id === open);
  if (!menu.length && !header.length) return null;
  const close = () => setOpen(null);
  return (
    <Box component="nav" ref={nav} aria-label={t('Main categories')} onMouseLeave={close}
      onKeyDown={(e) => { if (e.key === 'Escape') close(); }}
      // The panel closes once the keyboard left the menu, and after a choice.
      onBlur={(e) => { if (!nav.current!.contains(e.relatedTarget)) close(); }}
      onClick={(e) => { if ((e.target as Element).closest('a')) close(); }}
      sx={{ display: { xs: 'none', md: 'block' }, position: 'relative', maxWidth: 1240, mx: 'auto', px: 1, pb: 0.5 }}>
      <Stack direction="row" sx={{ flexWrap: 'wrap' }}>
        {menu.map((c) => {
          const more = inside(c.id).length > 0;
          return (
            <Box key={c.id} onMouseEnter={() => setOpen(more ? c.id : null)} sx={{ display: 'flex', alignItems: 'center' }}>
              <Button component={RouterLink} to={listOf('category', c.slug)}>{c.name}</Button>
              {more && (
                <IconButton size="small" aria-label={t('What is in {{name}}', { name: c.name })} aria-expanded={open === c.id} onClick={() => setOpen(open === c.id ? null : c.id)} sx={{ ml: -1 }}>
                  <ExpandMore fontSize="small" />
                </IconButton>
              )}
            </Box>
          );
        })}
        {header.map((l) => <Button key={`${l.label} ${l.link}`} {...leading(l.link)} onMouseEnter={close}>{l.label}</Button>)}
      </Stack>
      {shown && <Panel category={shown} inside={inside} />}
    </Box>
  );
}
