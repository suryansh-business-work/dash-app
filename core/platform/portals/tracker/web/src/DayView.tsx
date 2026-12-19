/** Everything that is kept about one day of one person: what they see about themselves is what their manager sees. */
import {
  DayBars, Empty, errorMessage, hiddenText, notifyError, notifySuccess, numberText, PanelSection, PartsChart, ScrollBox, Stat, t, tn, tokens, useApi, useConfirm, usePortal,
  type ChartPart,
} from '@dashapp/platform-ui';
import ChevronLeft from '@mui/icons-material/ChevronLeft';
import ChevronRight from '@mui/icons-material/ChevronRight';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import IconButton from '@mui/material/IconButton';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, deleteShot, shotPath, thumbPath, type AppTime, type Claim, type Day, type Interval, type Mark, type Place, type Session, type Shot } from './api.ts';
import { BreakStats, ClaimStatus, clock, DAY_STATUS, HOUR, hours, Loaded, MINUTE, percent, wall, word } from './common.tsx';

type Who = Readonly<{ person: string; zone: string }>;

const MOST_APPS = 7;
/** The minutes of the apps that took the most time, and the rest as one part. Window titles are in the list of pieces below. */
export function appParts(apps: readonly AppTime[]): ChartPart[] {
  const sums = new Map<string, number>();
  for (const app of apps) sums.set(app.name, (sums.get(app.name) ?? 0) + app.ms);
  const all = [...sums].map(([label, ms]) => ({ label, value: Math.round(ms / MINUTE) })).sort((a, b) => b.value - a.value);
  const rest = all.slice(MOST_APPS).reduce((sum, p) => sum + p.value, 0);
  return rest > 0 ? [...all.slice(0, MOST_APPS), { label: t('Everything else'), value: rest }] : all;
}

function shotName(shot: Shot, zone: string): string {
  const time = clock(shot.takenAt, zone);
  return shot.screen > 0 ? t('{{time}}, screen {{n}}', { time, n: shot.screen + 1 }) : time;
}

/** The pictures of a day by the hour on the person's clock. */
function byHour(shots: readonly Shot[], zone: string) {
  const hoursOf = new Map<number, { from: number; label: string; shots: Shot[] }>();
  for (const shot of shots) {
    const past = shot.takenAt - wall(shot.takenAt, zone).getMinutes() * MINUTE;
    const from = past - past % MINUTE;
    const hour = hoursOf.get(from) ?? { from, label: `${clock(from, zone)} – ${clock(from + HOUR, zone)}`, shots: [] };
    hour.shots.push(shot);
    hoursOf.set(from, hour);
  }
  return [...hoursOf.values()];
}

/** May this person delete it now? Owners and admins may at any time. */
export const mayDelete = (shot: Shot, own: boolean, day: Day, now = Date.now()): boolean => day.mayDelete && (!own || (shot.deletableUntil !== null && shot.deletableUntil > now));

function Viewer({ shots, index, onIndex, onClose, who, day, own, onDeleted }: Readonly<{
  shots: Shot[]; index: number; onIndex: (index: number) => void; onClose: () => void; who: Who; day: Day; own: boolean; onDeleted: () => void;
}>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const shot = shots[index]!;
  const name = shotName(shot, who.zone);
  const step = (by: number) => { if (by && shots[index + by]) onIndex(index + by); };
  const remove = async () => {
    if (!await confirm({ title: t('Delete this screenshot?'), message: t('It is gone for everybody, also for you. The time stays.'), confirmLabel: t('Delete'), destructive: true })) return;
    try {
      await deleteShot(org.slug, shot.id, who.person);
      notifySuccess(t('The screenshot was deleted.'));
      onDeleted();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Dialog open onClose={onClose} maxWidth="lg" fullWidth aria-labelledby="shot-title" onKeyDown={(e) => step({ ArrowLeft: -1, ArrowRight: 1 }[e.key] ?? 0)}>
      <DialogTitle id="shot-title">{name}</DialogTitle>
      <DialogContent dividers sx={{ p: 0 }}>
        <Box component="img" src={shotPath(org.slug, shot.id, who.person)} alt={t('Screenshot taken at {{time}}', { time: name })} sx={{ display: 'block', width: '100%', height: 'auto', aspectRatio: `${shot.width} / ${shot.height}` }} />
      </DialogContent>
      <DialogActions sx={{ flexWrap: 'wrap', gap: 1 }}>
        <IconButton aria-label={t('Previous screenshot')} disabled={index === 0} onClick={() => onIndex(index - 1)}><ChevronLeft fontSize="small" /></IconButton>
        <Typography variant="body2" aria-live="polite">{t('{{n}} of {{all}}', { n: index + 1, all: shots.length })}</Typography>
        <IconButton aria-label={t('Next screenshot')} disabled={index === shots.length - 1} onClick={() => onIndex(index + 1)}><ChevronRight fontSize="small" /></IconButton>
        <Box sx={{ flexGrow: 1 }} />
        {mayDelete(shot, own, day) && <Button color="error" onClick={() => void remove()}>{t('Delete')}</Button>}
        <Button color="inherit" onClick={onClose}>{t('Close')}</Button>
      </DialogActions>
    </Dialog>
  );
}

const Activity = ({ share }: Readonly<{ share: number | null }>) => (share === null ? null : <> · {t('{{share}} activity', { share: percent(share) })}</>);

function Thumb({ shot, who, onOpen }: Readonly<{ shot: Shot; who: Who; onOpen: () => void }>) {
  const { org } = usePortal();
  return (
    <ButtonBase onClick={onOpen} sx={{ width: '100%', display: 'block', textAlign: 'left', border: 1, borderColor: 'divider', borderRadius: 1, overflow: 'hidden', '&:focus-visible': { outline: `2px solid ${tokens.focus}` } }}>
      <Box component="img" loading="lazy" src={thumbPath(org.slug, shot.id, who.person)} alt="" sx={{ display: 'block', width: '100%', aspectRatio: '16 / 10', objectFit: 'cover', bgcolor: tokens.sunken }} />
      <Box component="span" sx={{ display: 'block', px: 1, py: 0.5, fontSize: '0.8125rem' }}>
        {shotName(shot, who.zone)}{shot.blurred ? ` · ${t('blurred')}` : ''}{shot.webcam ? ` · ${t('with camera')}` : ''}<Activity share={shot.activity} />
      </Box>
    </ButtonBase>
  );
}

/** The pictures of a day. Somebody else's are shown only when asked for, because every look is written down for them to see. */
function Screenshots({ day, who, own, onDeleted }: Readonly<{ day: Day; who: Who; own: boolean; onDeleted: () => void }>) {
  const [shown, setShown] = useState(own);
  const [open, setOpen] = useState<number | null>(null);
  const shots = day.screenshots;
  if (shots.length === 0) return <Empty>{t('No screenshots on this day.')}</Empty>;
  if (!shown) {
    return (
      <Alert severity="info" action={<Button color="inherit" size="small" onClick={() => setShown(true)}>{t('Show screenshots')}</Button>}>
        {tn(shots.length, '{{count}} screenshot.', '{{count}} screenshots.')} {t('{{name}} can see who looked at their screenshots, and when.', { name: day.person.name })}
      </Alert>
    );
  }
  return (
    <>
      {byHour(shots, who.zone).map((hour) => (
        <Box key={hour.from} sx={{ '& + &': { mt: 1.5 } }}>
          <Typography variant="caption" component="p" aria-hidden color="text.secondary" sx={{ mb: 0.5 }}>{hour.label}</Typography>
          <Box component="ul" aria-label={t('Screenshots, {{hour}}', { hour: hour.label })} sx={{ m: 0, p: 0, listStyle: 'none', display: 'grid', gap: 1, gridTemplateColumns: 'repeat(auto-fill, minmax(140px, 1fr))' }}>
            {hour.shots.map((shot) => (
              <li key={shot.id}><Thumb shot={shot} who={who} onOpen={() => setOpen(shots.indexOf(shot))} /></li>
            ))}
          </Box>
        </Box>
      ))}
      {open !== null && <Viewer shots={shots} index={open} onIndex={setOpen} onClose={() => setOpen(null)} who={who} day={day} own={own} onDeleted={() => { setOpen(null); onDeleted(); }} />}
    </>
  );
}

function Sessions({ sessions, zone }: Readonly<{ sessions: Session[]; zone: string }>) {
  if (sessions.length === 0) return <Empty>{t('Nothing was recorded on this day.')}</Empty>;
  return (
    <ScrollBox label={t('Sessions')}>
      <Table size="small" aria-label={t('Sessions')}>
        <TableHead><TableRow>
          <TableCell>{t('From and to')}</TableCell><TableCell>{t('Worked on')}</TableCell><TableCell align="right">{t('Worked')}</TableCell>
          <TableCell align="right">{t('Idle')}</TableCell><TableCell align="right">{t('Keys')}</TableCell><TableCell align="right">{t('Clicks')}</TableCell>
        </TableRow></TableHead>
        <TableBody>
          {sessions.map((s) => (
            <TableRow key={s.id}>
              <TableCell sx={{ whiteSpace: 'nowrap' }}>{clock(s.startedAt, zone)} – {s.endedAt ? clock(s.endedAt, zone) : t('now')}</TableCell>
              <TableCell sx={{ minWidth: 160 }}>{[s.project || t('No project'), s.task, s.note].filter(Boolean).join(' · ')}</TableCell>
              <TableCell align="right">{hours(s.activeMs)}</TableCell><TableCell align="right">{hours(s.idleMs)}</TableCell>
              <TableCell align="right">{numberText(s.keys)}</TableCell><TableCell align="right">{numberText(s.clicks)}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

/** The pieces the app sent, as bars: the part with the keyboard or mouse in use and the idle part. */
function Pieces({ intervals, zone }: Readonly<{ intervals: Interval[]; zone: string }>) {
  const text = (i: Interval) => t('{{from}} to {{to}}: {{active}} active, {{idle}} idle, {{keys}} keys, {{clicks}} clicks', {
    from: clock(i.startedAt, zone), to: clock(i.endedAt, zone), active: hours(i.activeMs), idle: hours(i.idleMs), keys: numberText(i.keys), clicks: numberText(i.clicks),
  });
  const titles = intervals.flatMap((i) => i.apps.filter((a) => a.title).map((a) => ({ at: i.startedAt, ...a })));
  return (
    <Stack spacing={1.5}>
      <DayBars
        label={t('Activity through the day')}
        bars={intervals.map((i) => ({ key: String(i.startedAt), text: text(i), parts: [{ value: i.idleMs, color: 'divider' }, { value: i.activeMs, color: 'success.main' }] }))}
      />
      <Typography variant="caption" color="text.secondary">{t('Green: the keyboard or mouse was in use. Keys and clicks are only counted; what was typed is never recorded.')}</Typography>
      {titles.length > 0 && (
        <Box component="details">
          <Box component="summary" sx={{ cursor: 'pointer', minHeight: 24 }}>{tn(titles.length, '{{count}} window title', '{{count}} window titles')}</Box>
          <Box component="ul" sx={{ m: 0, mt: 1, pl: 2.5 }}>
            {titles.map((w, i) => <Typography key={`${w.at}-${i}`} component="li" variant="body2" sx={{ overflowWrap: 'anywhere' }}>{clock(w.at, zone)} · {w.name}: {w.title} ({hours(w.ms)})</Typography>)}
          </Box>
        </Box>
      )}
    </Stack>
  );
}

export function Places({ places, zone }: Readonly<{ places: Place[]; zone: string }>) {
  return (
    <Box component="ul" sx={{ m: 0, pl: 2.5 }}>
      {places.map((p) => (
        <Typography key={p.id} component="li" variant="body2">
          {clock(p.at, zone)} · {p.kind === 'attendance' && <>{t('attendance')} · </>}{t('within {{meters}} m of', { meters: numberText(p.accuracy) })}{' '}
          <Link href={`https://www.openstreetmap.org/?mlat=${p.latitude}&mlon=${p.longitude}#map=16/${p.latitude}/${p.longitude}`} target="_blank" rel="noreferrer">
            {p.latitude.toFixed(4)}, {p.longitude.toFixed(4)}<Box component="span" sx={hiddenText}> {t('(opens a map in a new tab)')}</Box>
          </Link>
        </Typography>
      ))}
    </Box>
  );
}

const Marked = ({ mark, zone }: Readonly<{ mark: Mark; zone: string }>) => (
  <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{[mark.label, clock(mark.at, zone), mark.note].filter(Boolean).join(' · ')}</Typography>
);

export const Claims = ({ claims }: Readonly<{ claims: Claim[] }>) => (
  <Stack spacing={1}>
    {claims.map((c) => (
      <Stack key={c.id} direction="row" useFlexGap sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="body2">{[c.from, hours(c.minutes * MINUTE), c.note].filter(Boolean).join(' · ')}</Typography><ClaimStatus value={c.status} />
      </Stack>
    ))}
  </Stack>
);

function Details({ data, who, own, onDeleted }: Readonly<{ data: Day; who: Who; own: boolean; onDeleted: () => void }>) {
  const line = data.day;
  return (
    <Stack spacing={2.5}>
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(140px, 1fr))' }}>
        <Stat label={t('Worked')} value={hours(line.workedMs)} hint={t('of {{time}} expected', { time: hours(line.targetMs) })} />
        <Stat label={t('Away from the computer')} value={hours(line.offComputerMs)} />
        <Stat label={t('Idle')} value={hours(line.idleMs)} />
        <Stat label={t('Activity')} value={percent(line.activity)} hint={line.name || word(DAY_STATUS, line.status)[0]} />
        <BreakStats breaks={line.breaks} />
      </Box>
      {data.detailsGone && <Alert severity="info">{t('The details of this day were deleted after the time your organization keeps them. The hours stay.')}</Alert>}
      {data.attendance && <PanelSection title={t('Attendance')}><Marked mark={data.attendance} zone={who.zone} /></PanelSection>}
      <PanelSection title={t('Sessions')}><Sessions sessions={data.sessions} zone={who.zone} /></PanelSection>
      {data.intervals.length > 0 && <PanelSection title={t('Through the day')}><Pieces intervals={data.intervals} zone={who.zone} /></PanelSection>}
      {data.apps.length > 0 && <PartsChart title={t('Minutes per app')} parts={appParts(data.apps)} format={(m) => hours(m * MINUTE)} />}
      <PanelSection title={t('Screenshots')}><Screenshots day={data} who={who} own={own} onDeleted={onDeleted} /></PanelSection>
      {data.claims.length > 0 && <PanelSection title={t('Off-computer time')}><Claims claims={data.claims} /></PanelSection>}
      {data.places.length > 0 && <PanelSection title={t('Places')}><Places places={data.places} zone={who.zone} /></PanelSection>}
      <Typography variant="caption" color="text.secondary">{t('Times are in {{zone}}.', { zone: who.zone })}</Typography>
    </Stack>
  );
}

export function DayView({ day, person, own, onChange }: Readonly<{ day: string; person: string; own: boolean; onChange: () => void }>) {
  const { org } = usePortal();
  const state = useApi<Day>(api(org.slug, 'day', { day, person }));
  return (
    <Loaded state={state}>{(data) => (
      <Details data={data} who={{ person, zone: data.person.timeZone }} own={own} onDeleted={() => { state.reload(); onChange(); }} />
    )}</Loaded>
  );
}
