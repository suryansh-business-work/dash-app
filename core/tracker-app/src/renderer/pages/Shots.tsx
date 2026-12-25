import { Box, Button, ButtonBase, Dialog, DialogActions, DialogContent, DialogTitle, Skeleton, Stack, Typography } from '@mui/material';
import DeleteIcon from '@mui/icons-material/DeleteOutlined';
import { useCallback, useId, useState } from 'react';
import type { DayShot } from '../../shared/api.ts';
import { t } from '../../shared/texts.ts';
import { useAction, useApp, useCall, useLoad } from '../bridge.tsx';
import { timeOf } from '../format.ts';
import { ConfirmDialog } from '../kit/ConfirmDialog.tsx';
import { ErrorLine, Loading } from '../kit/layout.tsx';

/** Pictures that are loaded at first, and with each "more": a day can have hundreds. */
const STEP = 24;

const usePicture = (id: string, size: 'thumb' | 'full') => {
  const call = useCall();
  return useLoad(useCallback(() => call('shot.picture', { id, size }), [call, id, size]));
};

/** The person's screenshots of a day, with how active the time around each was. */
export function Shots({ shots, onDeleted }: Readonly<{ shots: readonly DayShot[]; onDeleted: () => void }>) {
  const { account, settings } = useApp();
  const call = useCall();
  const { error, run } = useAction();
  const [asked, setAsked] = useState<DayShot | null>(null);
  const [large, setLarge] = useState<DayShot | null>(null);
  const [shown, setShown] = useState(STEP);
  const inApp = settings!.screenshots.inApp;
  return (
    <Stack spacing={2}>
      <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t(inApp ? 'time.shotLook' : 'time.shotHint')} {t('time.shotZone', { zone: account!.person.timeZone })}</Typography>
      <ErrorLine text={error} />
      <Box><Button onClick={() => void run(() => call('open', { what: 'myTime' }))}>{t('time.shotOpen')}</Button></Box>
      <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none', display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 240px), 1fr))' }}>
        {shots.slice(0, shown).map((shot) => <ShotItem key={shot.id} shot={shot} onOpen={inApp ? setLarge : null} onDelete={setAsked} />)}
      </Box>
      {shots.length > shown && <Box><Button onClick={() => setShown(shown + STEP)}>{t('time.shotMore')}</Button></Box>}
      {large && <Large shot={large} onClose={() => setLarge(null)} />}
      {asked && (
        <ConfirmDialog
          title={t('time.shotAsk')} text={t('time.shotAskText')} action={t('app.delete')} onClose={() => setAsked(null)}
          onConfirm={async () => {
            await call('shot.delete', { id: asked.id });
            onDeleted();
          }}
        />
      )}
    </Stack>
  );
}

const useValues = ({ screen, takenAt }: DayShot) => ({ screen, time: timeOf(takenAt, useApp().account!.person.timeZone) });

function ShotItem({ shot, onOpen, onDelete }: Readonly<{ shot: DayShot; onOpen: ((shot: DayShot) => void) | null; onDelete: (shot: DayShot) => void }>) {
  const { settings, now, serverOffsetMs } = useApp();
  const values = useValues(shot);
  const { activity, blurred, webcam } = shot;
  const facts = [activity !== null && t('time.shotActivity', { value: activity }), blurred && t('time.shotBlurred'), webcam && t('time.shotWebcam')].filter(Boolean).join(', ');
  return (
    <Stack component="li" spacing={1} sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 1.5 }}>
      {onOpen && <Thumb id={shot.id} label={t('time.shotShow', values)} onOpen={() => onOpen(shot)} />}
      <Box>
        <Typography variant="body2" sx={{ fontWeight: 600 }}>{t('time.shot', values)}</Typography>
        <Typography variant="body2" sx={{ color: 'text.secondary' }}>{facts}</Typography>
      </Box>
      {settings!.deleteScreenshots.allowed && shot.deletableUntil > now + serverOffsetMs
        ? <Box><Button size="small" startIcon={<DeleteIcon />} aria-label={t('time.shotDelete', values)} onClick={() => onDelete(shot)}>{t('app.delete')}</Button></Box>
        : <Typography variant="caption">{t('time.shotLocked')}</Typography>}
    </Stack>
  );
}

function Thumb({ id, label, onOpen }: Readonly<{ id: string; label: string; onOpen: () => void }>) {
  const { data, error } = usePicture(id, 'thumb');
  if (error) return <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('time.shotFailed')}</Typography>;
  if (!data) return <Skeleton variant="rectangular" sx={{ width: '100%', height: 'auto', aspectRatio: '16 / 9' }} />;
  return (
    <ButtonBase aria-label={label} onClick={onOpen} sx={{ width: '100%', aspectRatio: '16 / 9', bgcolor: 'background.default', borderRadius: 1, overflow: 'hidden' }}>
      <Box component="img" src={data} alt="" sx={{ width: '100%', height: '100%', objectFit: 'contain' }} />
    </ButtonBase>
  );
}

/** One picture, large. It leaves this window when it is closed. */
function Large({ shot, onClose }: Readonly<{ shot: DayShot; onClose: () => void }>) {
  const heading = useId();
  const title = t('time.shot', useValues(shot));
  const picture = usePicture(shot.id, 'full');
  return (
    <Dialog open onClose={onClose} aria-labelledby={heading} maxWidth="lg" fullWidth>
      <DialogTitle id={heading}>{title}</DialogTitle>
      <DialogContent>
        <Loading from={picture}>{(address) => <Box component="img" src={address} alt={title} sx={{ display: 'block', width: '100%', height: 'auto', border: 1, borderColor: 'divider' }} />}</Loading>
      </DialogContent>
      <DialogActions><Button variant="contained" autoFocus onClick={onClose}>{t('app.close')}</Button></DialogActions>
    </Dialog>
  );
}
