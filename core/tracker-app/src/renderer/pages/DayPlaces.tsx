import { Box, Button, Stack, Typography } from '@mui/material';
import PlaceIcon from '@mui/icons-material/PlaceOutlined';
import { useCallback } from 'react';
import { t } from '../../shared/texts.ts';
import { useAction, useApp, useCall, useLoad } from '../bridge.tsx';
import { numberOf, timeOf } from '../format.ts';
import { Empty, ErrorLine, Loading } from '../kit/layout.tsx';

/** Where the person was on a day, as the server keeps it. No map is loaded here: a press opens one in the browser. */
export function DayPlaces({ day }: Readonly<{ day: string }>) {
  const zone = useApp().account!.person.timeZone;
  const call = useCall();
  const { error, run } = useAction();
  const places = useLoad(useCallback(() => call('places.list', { day }), [call, day]));
  return (
    <Loading from={places}>
      {(list) => (list.length === 0 ? <Empty text={t('time.noPlaces')} /> : (
        <Stack spacing={1.5}>
          <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('time.placeHint')}</Typography>
          <ErrorLine text={error} />
          <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none', display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 280px), 1fr))' }}>
            {list.map(({ id, at, latitude, longitude, accuracy, kind }) => {
              const time = timeOf(at, zone);
              return (
                <Stack component="li" key={id} direction="row" spacing={1} sx={{ alignItems: 'center', justifyContent: 'space-between', border: 1, borderColor: 'divider', borderRadius: 1, p: 1.5 }}>
                  <Box>
                    <Typography variant="body2" sx={{ fontWeight: 600 }}>{t('time.place', { time, meters: numberOf(Math.round(accuracy)) })}</Typography>
                    <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t(kind === 'attendance' ? 'time.placeMark' : 'time.placeTrack')}</Typography>
                  </Box>
                  <Button size="small" startIcon={<PlaceIcon />} aria-label={t('time.placeOpen', { time })} onClick={() => void run(() => call('place.open', { latitude, longitude }))}>{t('time.placeMap')}</Button>
                </Stack>
              );
            })}
          </Box>
        </Stack>
      ))}
    </Loading>
  );
}
