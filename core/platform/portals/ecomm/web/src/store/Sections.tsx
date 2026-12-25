/** The sections a shop arranges for its first page and its deals: pictures with words, products, categories, reasons to buy, a sale with the time that is left. Staff see the same in their preview. */
import { hiddenText, t, tn } from '@dashapp/platform-ui';
import AccessTime from '@mui/icons-material/AccessTimeOutlined';
import AssignmentReturn from '@mui/icons-material/AssignmentReturnOutlined';
import CardGiftcard from '@mui/icons-material/CardGiftcardOutlined';
import ChatBubble from '@mui/icons-material/ChatBubbleOutlineOutlined';
import ChevronLeft from '@mui/icons-material/ChevronLeft';
import ChevronRight from '@mui/icons-material/ChevronRight';
import CreditCard from '@mui/icons-material/CreditCardOutlined';
import Lock from '@mui/icons-material/LockOutlined';
import Pause from '@mui/icons-material/Pause';
import PlayArrow from '@mui/icons-material/PlayArrow';
import Shield from '@mui/icons-material/ShieldOutlined';
import Spa from '@mui/icons-material/SpaOutlined';
import StarBorder from '@mui/icons-material/StarBorder';
import TruckIcon from '@mui/icons-material/LocalShippingOutlined';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useEffect, useState, type ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { listOf, useStore, type Group, type ProductCard, type ShownItem, type ShownSection } from './api.ts';
import { Cards, leading, Picture, Prose, Said } from './parts.tsx';

/** What a point can be drawn with; the server takes these names. */
export const ICONS: Record<string, { label: string; Icon: typeof Lock }> = {
  truck: { label: 'Truck', Icon: TruckIcon }, shield: { label: 'Shield', Icon: Shield }, return: { label: 'Coming back', Icon: AssignmentReturn }, star: { label: 'Star', Icon: StarBorder },
  chat: { label: 'Speech bubble', Icon: ChatBubble }, gift: { label: 'Gift', Icon: CardGiftcard }, leaf: { label: 'Leaf', Icon: Spa }, clock: { label: 'Clock', Icon: AccessTime },
  card: { label: 'Bank card', Icon: CreditCard }, lock: { label: 'Lock', Icon: Lock },
};

/** The title of a section, with its link at the end of the line. */
function Heading({ title, text, link, button }: Readonly<{ title: string; text?: string | null; link?: string; button?: string }>) {
  if (!title && !text && !link) return null;
  return (
    <Stack direction="row" sx={{ alignItems: 'baseline', gap: 2, mb: 1.5, flexWrap: 'wrap' }}>
      <Box sx={{ flexGrow: 1, minWidth: 0 }}>
        {title && <Typography variant="h2" sx={{ overflowWrap: 'anywhere' }}>{title}</Typography>}
        {text && <Typography variant="body2" color="text.secondary" sx={{ whiteSpace: 'pre-line' }}>{text}</Typography>}
      </Box>
      {link && <Link {...leading(link)}>{button || t('See all')}{title && <Said>{` ${t('of {{title}}', { title })}`}</Said>}</Link>}
    </Stack>
  );
}

type Row = { title: string; text?: string | null; more?: Record<string, string> | null; link?: string; button?: string; products: readonly ProductCard[] };
/** Products under a title; "See all" opens the whole list. */
export function ProductRow({ title, text, more, link, button, products }: Readonly<Row>) {
  const all = more && (more.sale ? '/deals' : `/shop?${new URLSearchParams(more).toString()}`);
  return (
    <Box component="section" aria-label={title || t('Products')}>
      <Heading title={title} text={text} link={link || all || undefined} button={button} />
      <Cards products={products} label={title || t('Products')} />
    </Box>
  );
}

/** A picture as wide as its place, with another one for phones. */
function Wide({ item, ratio, phoneRatio }: Readonly<{ item: ShownItem; ratio: string; phoneRatio: string }>) {
  const { image } = useStore();
  const { picture, phonePicture } = item;
  if (!picture) return null;
  return (
    <Box component="picture" sx={{ display: 'block', width: '100%', alignSelf: 'stretch', aspectRatio: { xs: phoneRatio, sm: ratio } }}>
      {phonePicture && <source media="(max-width: 599px)" srcSet={image(phonePicture)} />}
      <Box component="img" src={image(picture)} alt="" loading="lazy" sx={{ display: 'block', width: '100%', height: '100%', objectFit: 'cover' }} />
    </Box>
  );
}

/** The words over a picture, dark enough behind them whatever the picture is. */
const OVER = { zIndex: 1, color: '#ffffff', background: 'linear-gradient(90deg, rgba(0, 0, 0, 0.72), rgba(0, 0, 0, 0.45))' };
const ALONE = { bgcolor: 'action.hover', minHeight: { xs: 220, sm: 280 } };

function Slide({ item }: Readonly<{ item: ShownItem }>) {
  const words = item.eyebrow || item.title || item.text || item.button;
  return (
    <Box sx={{ display: 'grid', '& > *': { gridArea: '1 / 1', minWidth: 0 } }}>
      <Wide item={item} ratio="3 / 1" phoneRatio="4 / 5" />
      {words && (
        <Stack spacing={1} sx={{ ...(item.picture ? OVER : ALONE), justifyContent: 'center', alignItems: 'flex-start', px: { xs: 3, md: 8 }, pt: 3, pb: 7 }}>
          {item.eyebrow && <Typography variant="body2" sx={{ fontWeight: 600 }}>{item.eyebrow}</Typography>}
          {item.title && <Typography variant="h1" component="h2" sx={{ overflowWrap: 'anywhere', maxWidth: 640 }}>{item.title}</Typography>}
          {item.text && <Typography sx={{ maxWidth: 560, whiteSpace: 'pre-line' }}>{item.text}</Typography>}
          {item.link && <Button {...leading(item.link)} variant="contained" color="inherit" sx={{ color: 'common.black', bgcolor: 'common.white', '&:hover': { bgcolor: 'grey.200' } }}>{item.button || t('Have a look')}</Button>}
        </Stack>
      )}
    </Box>
  );
}

/** How long a slide stays, in milliseconds. */
const STAY = 6000;
const still = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;

/** One slide at a time. They go on by themselves until somebody stops them, and not at all for people who asked for less movement. */
function Slider({ section }: Readonly<{ section: ShownSection }>) {
  const { items, title } = section;
  const [at, setAt] = useState(0);
  const [playing, setPlaying] = useState(() => !still());
  const several = items.length > 1;
  const go = (by: number) => setAt((now) => (now + by + items.length) % items.length);
  useEffect(() => {
    if (!playing || !several) return;
    const timer = window.setInterval(() => go(1), STAY);
    return () => window.clearInterval(timer);
  }, [playing, several, items.length]);
  const turn = (by: number) => { setPlaying(false); go(by); };
  // Fewer slides than before, in the preview.
  const now = Math.min(at, items.length - 1);
  const round = { bgcolor: 'background.paper', color: 'text.primary', '&:hover': { bgcolor: 'background.default' }, width: 44, height: 44 };
  return (
    <Box component="section" aria-roledescription="carousel" aria-label={title || t('News of the shop')} sx={{ position: 'relative', borderRadius: 2, overflow: 'hidden' }}>
      <Box role="group" aria-roledescription="slide" aria-label={t('{{value}} of {{count}}', { value: now + 1, count: items.length })} aria-live={playing ? 'off' : 'polite'}><Slide item={items[now]!} /></Box>
      {several && (
        <Stack direction="row" sx={{ position: 'absolute', right: 12, bottom: 8, gap: 1 }}>
          <IconButton aria-label={t('Slide before')} onClick={() => turn(-1)} sx={round}><ChevronLeft /></IconButton>
          <IconButton aria-label={playing ? t('Stop the slides') : t('Play the slides')} onClick={() => setPlaying(!playing)} sx={round}>{playing ? <Pause /> : <PlayArrow />}</IconButton>
          <IconButton aria-label={t('Next slide')} onClick={() => turn(1)} sx={round}><ChevronRight /></IconButton>
        </Stack>
      )}
    </Box>
  );
}

const LIST = { listStyle: 'none', m: 0, p: 0 };
const grid = (least: number) => ({ ...LIST, display: 'grid', gap: 1.5, gridTemplateColumns: `repeat(auto-fit, minmax(min(100%, ${least}px), 1fr))` });
/** Things in one line that slides sideways on a small screen. */
const LINE = { ...LIST, display: 'flex', gap: 1.5, overflowX: 'auto', pb: 1 };

function Banner({ item, narrow }: Readonly<{ item: ShownItem; narrow: boolean }>) {
  const words = item.eyebrow || item.title || item.text;
  const name = item.title || item.button || t('Have a look');
  return (
    <Paper component="li" variant="outlined" sx={{ overflow: 'hidden', position: 'relative', minHeight: 44, ...(narrow && { flex: '0 0 min(78%, 300px)' }), '&:focus-within': { outline: 2, outlineColor: 'primary.main' } }}>
      <Wide item={item} ratio="16 / 9" phoneRatio="16 / 9" />
      {words && (
        <Box sx={{ p: 1.5 }}>
          {item.eyebrow && <Typography variant="caption" color="text.secondary">{item.eyebrow}</Typography>}
          {item.title && <Typography component="h3" sx={{ fontWeight: 650, overflowWrap: 'anywhere' }}>{item.title}</Typography>}
          {item.text && <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{item.text}</Typography>}
        </Box>
      )}
      {/* The whole banner can be pressed. */}
      {item.link && (
        <Box sx={words ? { px: 1.5, pb: 1.5 } : {}}>
          <Link {...leading(item.link)} aria-label={name} sx={{ '&::after': { content: '""', position: 'absolute', inset: 0 } }}>{words && (item.button || t('Have a look'))}</Link>
        </Box>
      )}
    </Paper>
  );
}

function Points({ items }: Readonly<{ items: readonly ShownItem[] }>) {
  return (
    <Box component="ul" sx={grid(200)}>
      {items.map((item, i) => {
        const { Icon } = ICONS[item.icon] ?? ICONS.star!;
        return (
          <Stack key={`${i}-${item.title}`} component="li" direction="row" spacing={1.5} sx={{ alignItems: 'flex-start' }}>
            <Icon aria-hidden />
            <Box sx={{ minWidth: 0 }}>
              <Typography component="h3" sx={{ fontWeight: 650, overflowWrap: 'anywhere' }}>{item.link ? <Link {...leading(item.link)}>{item.title}</Link> : item.title}</Typography>
              {item.text && <Typography variant="body2" color="text.secondary">{item.text}</Typography>}
            </Box>
          </Stack>
        );
      })}
    </Box>
  );
}

/** Categories or brands with their pictures: in a grid, or small and round in one line. */
export function Groups({ groups, look = 'grid', label, of }: Readonly<{ groups: ReadonlyArray<Pick<Group, 'slug' | 'name' | 'image'>>; look?: ShownSection['look']; label: string; of: 'category' | 'brand' }>) {
  const line = look === 'row';
  return (
    <Box component="ul" aria-label={label} sx={line ? LINE : { ...LIST, display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(120px, 1fr))' }}>
      {groups.map((g) => (
        <Paper key={g.slug} component="li" variant={line ? 'elevation' : 'outlined'} elevation={0} sx={{ p: 1, textAlign: 'center', overflowWrap: 'anywhere', position: 'relative', ...(line && { flex: '0 0 96px', '& > div': { borderRadius: '50%' } }) }}>
          <Picture id={g.image} />
          <Typography variant={line ? 'body2' : 'body1'} sx={{ mt: 1 }}><Link component={RouterLink} to={listOf(of, g.slug)} sx={{ '&::after': { content: '""', position: 'absolute', inset: 0 } }}>{g.name}</Link></Typography>
        </Paper>
      ))}
    </Box>
  );
}

const two = (n: number) => String(n).padStart(2, '0');
/** "2 days 03:04:05", or null when it is over. */
export function leftOf(until: string, now: number): string | null {
  const s = Math.floor((Date.parse(until) - now) / 1000);
  if (!(s > 0)) return null;
  const days = Math.floor(s / 86_400);
  return `${days > 0 ? `${tn(days, '{{count}} day', '{{count}} days')} ` : ''}${two(Math.floor(s / 3600) % 24)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
}

function Countdown({ until }: Readonly<{ until: string }>) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  const left = leftOf(until, now);
  return (
    <Typography role="timer" sx={{ fontWeight: 650, fontVariantNumeric: 'tabular-nums', mb: 1.5 }}>{left ? t('Ends in {{left}}', { left }) : t('This has ended.')}</Typography>
  );
}

function Sale({ section }: Readonly<{ section: ShownSection }>) {
  const tabs = section.tabs!;
  const [picked, setPicked] = useState(0);
  const open = tabs.find((s) => s.off === picked) ?? tabs[0]!;
  const name = section.title || t('Deals');
  return (
    <Box component="section" aria-label={name}>
      <Heading title={section.title} text={section.text} link={section.link || '/deals'} button={section.button} />
      {section.until && <Countdown until={section.until} />}
      {tabs.length > 1 && (
        <Tabs value={open.off} onChange={(_, next: number) => setPicked(next)} variant="scrollable" allowScrollButtonsMobile aria-label={t('{{name}}: how much is off', { name })} sx={{ mb: 1.5 }}>
          {tabs.map(({ off }) => <Tab key={off} value={off} label={off ? t('{{off}}% off or more', { off }) : t('All')} />)}
        </Tabs>
      )}
      <Cards products={open.products} label={name} />
    </Box>
  );
}

function Delivery({ section }: Readonly<{ section: ShownSection }>) {
  const { money } = useStore();
  const { amount, everywhere } = section;
  const said = amount ? t('Delivery is free from {{amount}}', { amount: money(amount) }) : t('Delivery is free');
  return (
    <Alert severity="success" icon={<TruckIcon />}>
      <strong>{section.title || said}.</strong> {section.title && `${said}.`} {section.text} {!everywhere && t('It depends on where it goes.')} {section.link && <Link {...leading(section.link)}>{section.button || t('More')}</Link>}
    </Alert>
  );
}

const DRAW: Record<ShownSection['kind'], (section: ShownSection) => ReactNode> = {
  slider: (s) => <Slider section={s} />,
  banners: (s) => <Titled section={s}><Box component="ul" aria-label={s.title || t('Offers')} sx={s.look === 'row' ? LINE : grid(260)}>{s.items.map((item, i) => <Banner key={`${i}-${item.title}`} item={item} narrow={s.look === 'row'} />)}</Box></Titled>,
  points: (s) => <Titled section={s}><Points items={s.items} /></Titled>,
  products: (s) => <ProductRow title={s.title} text={s.text} more={s.more} link={s.link} button={s.button} products={s.products!} />,
  sale: (s) => <Sale section={s} />,
  categories: (s) => <Titled section={s}><Groups groups={s.groups!} look={s.look} label={s.title || t('Categories')} of="category" /></Titled>,
  brands: (s) => <Titled section={s}><Groups groups={s.groups!} look={s.look} label={s.title || t('Brands')} of="brand" /></Titled>,
  text: (s) => <Titled section={{ ...s, text: '' }}><Box sx={{ maxWidth: 760 }}><Prose text={s.text} /></Box></Titled>,
  delivery: (s) => <Delivery section={s} />,
};

function Titled({ section: s, children }: Readonly<{ section: ShownSection; children: ReactNode }>) {
  return <Box component="section" aria-label={s.title || undefined}><Heading title={s.title} text={s.text} link={s.link} button={s.button} />{children}</Box>;
}

export function Sections({ of }: Readonly<{ of: readonly ShownSection[] }>) {
  return <Stack spacing={4}>{of.map((s) => <Box key={s.id}>{DRAW[s.kind](s)}</Box>)}</Stack>;
}

/** The name of the page for people who do not see it, while its sections say the rest. */
export function Hidden({ children }: Readonly<{ children: ReactNode }>) {
  return <Typography variant="h1" sx={hiddenText}>{children}</Typography>;
}
