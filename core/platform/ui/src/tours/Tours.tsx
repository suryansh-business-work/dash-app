import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Popover from '@mui/material/Popover';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState, type KeyboardEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import { request } from '../api.ts';
import { sectionPath, usePortal } from '../context.ts';
import { t } from '../i18n/texts.ts';
import { tokens } from '../theme.ts';
import type { Tour, TourStep } from '../types.ts';
import { onPlayTour, START } from './tours.ts';

const LOOK_MS = 100;
/** A page that is still loading gets three seconds to show the part a step is about. */
const LOOKS = 30;

/** Opens the step's page and finds the part it is about: null while it is not on the screen (a closed menu on a phone). */
function useTarget(step: TourStep): HTMLElement | null {
  const { org } = usePortal();
  const navigate = useNavigate();
  const [found, setFound] = useState<HTMLElement | null>(null);
  useEffect(() => {
    setFound(null);
    if (step.section) navigate(sectionPath(org.slug, step.section));
    if (!step.target) return undefined;
    let looks = 0;
    let marked: HTMLElement | null = null;
    const timer = setInterval(() => {
      looks += 1;
      const all = document.querySelectorAll<HTMLElement>(`[data-tour=${JSON.stringify(step.target)}]`);
      marked = [...all].find((element) => element.getClientRects().length > 0) ?? null;
      if (marked || looks === LOOKS) clearInterval(timer);
      if (!marked) return;
      marked.scrollIntoView({ block: 'nearest' });
      Object.assign(marked.style, { outline: `3px solid ${tokens.focus}`, outlineOffset: '-3px' });
      setFound(marked);
    }, LOOK_MS);
    return () => {
      clearInterval(timer);
      if (marked) Object.assign(marked.style, { outline: '', outlineOffset: '' });
    };
  }, [step, org.slug, navigate]);
  return found;
}

const takeFocus = (card: HTMLElement | null) => card?.focus();

/**
 * One step of a tour: a small dialog next to the part it is about, or in the middle of the screen when that part is not
 * there. Keys: Enter or the right arrow go on, the left arrow goes back, Escape ends it. Each step takes the focus, so a
 * screen reader reads it.
 */
function TourCard({ tour, onEnd }: Readonly<{ tour: Tour; onEnd: () => void }>) {
  const [at, setAt] = useState(0);
  const step = tour.steps[at]!;
  const target = useTarget(step);
  const last = at === tour.steps.length - 1;
  const next = () => (last ? onEnd() : setAt(at + 1));
  const back = () => setAt(Math.max(0, at - 1));
  const onKey = (event: KeyboardEvent) => {
    if (event.key === 'ArrowRight') next();
    if (event.key === 'ArrowLeft') back();
  };
  return (
    <Popover
      open onClose={(_, why) => why === 'escapeKeyDown' && onEnd()} onKeyDown={onKey}
      anchorEl={target} anchorReference={target ? 'anchorEl' : 'none'}
      anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }} transformOrigin={{ vertical: 'top', horizontal: 'center' }}
      slotProps={{
        backdrop: { invisible: false, sx: { bgcolor: 'rgb(0 0 0 / 0.25)' } },
        paper: { sx: { width: 340, maxWidth: 'calc(100vw - 32px)', ...(target ? {} : { top: '50%', left: '50%', translate: '-50% -50%' }) } },
      }}
    >
      <Box key={at} ref={takeFocus} tabIndex={-1} role="dialog" aria-modal aria-labelledby="tour-title" aria-describedby="tour-text" sx={{ p: 2, outline: 'none' }}>
        <Typography variant="caption" component="p" color="text.secondary">{t('{{tour}}: {{step}} of {{steps}}', { tour: tour.title, step: at + 1, steps: tour.steps.length })}</Typography>
        <Typography id="tour-title" variant="h3" component="h2" sx={{ mt: 0.5 }}>{step.title}</Typography>
        <Typography id="tour-text" variant="body2" sx={{ mt: 0.5, mb: 2 }}>{step.text}</Typography>
        <Stack direction="row" sx={{ gap: 1, justifyContent: 'flex-end' }}>
          {!last && <Button color="inherit" onClick={onEnd} sx={{ mr: 'auto' }}>{t('End tour')}</Button>}
          {at > 0 && <Button color="inherit" onClick={back}>{t('Back')}</Button>}
          <Button variant="contained" color="inherit" onClick={next}>{last ? t('Done') : t('Next')}</Button>
        </Stack>
      </Box>
    </Popover>
  );
}

/**
 * The guided tours of a portal. One that the person has not seen is offered once, the short one first and a page's own
 * when they open that page; taking it or "Not now" is remembered for the person on the server. The account menu plays
 * every tour again.
 */
export function Tours({ tours, section }: Readonly<{ tours: readonly Tour[]; section: string }>) {
  const { session } = usePortal();
  const [seen, setSeen] = useState(session.tours);
  const [running, setRunning] = useState<string | null>(null);
  useEffect(() => onPlayTour(setRunning), []);
  const playing = tours.find((tour) => tour.id === running);
  const waiting = seen && tours.find((tour) => !seen.includes(tour.id) && (tour.id === START || tour.steps[0]!.section === section));

  const over = (id: string) => {
    setRunning(null);
    if (!seen || seen.includes(id)) return;
    setSeen([...seen, id]);
    // When this does not arrive, the tour is offered once more on the next visit.
    request(`/api/tours/${encodeURIComponent(id)}`, { method: 'PUT', body: {} }).catch(() => undefined);
  };

  if (playing) return <TourCard key={playing.id} tour={playing} onEnd={() => over(playing.id)} />;
  if (!waiting) return null;
  return (
    // A place of its own above the page: a card floating over it would lie on the buttons people came for.
    <Paper component="aside" square elevation={0} aria-label={t('Guided tour')} sx={{ px: { xs: 2, md: 3 }, py: 1, display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 1, flexShrink: 0, borderBottom: 1, borderColor: 'divider' }}>
      <Typography variant="subtitle2" component="p" sx={{ flexGrow: 1 }}>{t('New here? Take the tour “{{tour}}”.', { tour: waiting.title })}</Typography>
      <Stack direction="row" sx={{ gap: 1 }}>
        <Button color="inherit" onClick={() => over(waiting.id)}>{t('Not now')}</Button>
        <Button variant="contained" color="inherit" onClick={() => setRunning(waiting.id)}>{t('Show me')}</Button>
      </Stack>
    </Paper>
  );
}
