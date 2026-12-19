import Close from '@mui/icons-material/Close';
import Fullscreen from '@mui/icons-material/Fullscreen';
import FullscreenExit from '@mui/icons-material/FullscreenExit';
import NavigateNext from '@mui/icons-material/NavigateNext';
import Pause from '@mui/icons-material/Pause';
import PlayArrow from '@mui/icons-material/PlayArrow';
import Box from '@mui/material/Box';
import GlobalStyles from '@mui/material/GlobalStyles';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useEffect, useState, type ReactNode } from 'react';
import { BrandLogo } from '../brand/BrandLogo.tsx';
import { KpiTiles } from '../charts/KpiTiles.tsx';
import { ChartGrid, SpecChart } from '../charts/SpecChart.tsx';
import { t, uiLocale } from '../i18n/texts.ts';
import type { SessionOrg } from '../types.ts';
import type { BoardAnswer } from './api.ts';
import { useFullscreen, useWakeLock } from './useScreen.ts';

/** How many charts and numbers fit a screen that is read from across the room. */
const CHARTS = 4;
const NUMBERS = 8;
const TURN_MS = 20_000;

/** When the figures were read, and whether newer ones could not be. */
export function BoardStatus({ board, stale }: Readonly<{ board: BoardAnswer; stale: boolean }>) {
  const time = new Date(board.at).toLocaleTimeString(uiLocale());
  return (
    <Typography variant="body2" sx={{ color: stale ? 'warning.main' : 'text.secondary', whiteSpace: 'nowrap' }}>
      {stale ? t('No connection. Figures of {{time}}', { time }) : t('Updated {{time}}', { time })}
    </Typography>
  );
}

function Action({ label, onClick, children }: Readonly<{ label: string; onClick: () => void; children: ReactNode }>) {
  return <Tooltip title={label}><IconButton aria-label={label} onClick={onClick}>{children}</IconButton></Tooltip>;
}

type Props = Readonly<{ org: Pick<SessionOrg, 'name' | 'logo' | 'brand'>; board: BoardAnswer; stale: boolean; onLeave: () => void }>;

/**
 * A dashboard for a TV: one screen without a menu that does not scroll, with type that grows with it, and kept awake.
 * More than four charts take turns. On a phone or tablet it scrolls like a page.
 */
export function BoardScreen({ org, board, stale, onLeave }: Props) {
  useWakeLock();
  const full = useFullscreen();
  const wide = useMediaQuery('(min-width: 900px) and (min-height: 480px)');
  const calm = useMediaQuery('(prefers-reduced-motion: reduce)');
  const [chosen, setChosen] = useState<boolean | null>(null);
  const [turn, setTurn] = useState(0);
  const paused = chosen ?? calm;
  const pages = Math.max(1, Math.ceil(board.charts.length / CHARTS));
  const page = turn % pages;
  const charts = board.charts.slice(page * CHARTS, (page + 1) * CHARTS);
  const takesTurns = wide && pages > 1;

  useEffect(() => {
    if (!takesTurns || paused) return undefined;
    const timer = setInterval(() => setTurn((now) => now + 1), TURN_MS);
    return () => clearInterval(timer);
  }, [takesTurns, paused]);

  const columns = charts.length > 1 ? 2 : 1;
  return (
    <Box
      component="main"
      sx={{
        height: wide ? '100dvh' : 'auto', minHeight: '100dvh', overflow: wide ? 'hidden' : 'auto', bgcolor: 'background.default',
        p: { xs: 2, md: 'clamp(16px, 1.5vw, 48px)' }, display: 'flex', flexDirection: 'column', gap: 'clamp(16px, 1.2vw, 40px)',
      }}
    >
      {/* What is measured in rem grows with the screen: 16px up to 1880 wide, 32px on a 4K TV. */}
      {wide && <GlobalStyles styles={{ html: { fontSize: 'clamp(16px, min(0.85vw, 1.5vh), 40px)' } }} />}
      <Stack component="header" direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', columnGap: 2, rowGap: 1 }}>
        <BrandLogo org={org} />
        <Typography variant="h1" sx={{ flexGrow: 1 }}>{board.name}</Typography>
        <BoardStatus board={board} stale={stale} />
        <Stack direction="row">
          {takesTurns && (
            <>
              <Typography variant="body2" sx={{ alignSelf: 'center', mr: 1 }}>{t('{{page}} of {{pages}}', { page: page + 1, pages })}</Typography>
              <Action label={paused ? t('Change charts by itself') : t('Stay on these charts')} onClick={() => setChosen(!paused)}>{paused ? <PlayArrow /> : <Pause />}</Action>
              <Action label={t('Next charts')} onClick={() => setTurn(turn + 1)}><NavigateNext /></Action>
            </>
          )}
          {full && <Action label={full.on ? t('Leave full screen') : t('Full screen')} onClick={full.toggle}>{full.on ? <FullscreenExit /> : <Fullscreen />}</Action>}
          <Action label={t('Close the TV view')} onClick={onLeave}><Close /></Action>
        </Stack>
      </Stack>
      {board.kpis.length > 0 && <KpiTiles kpis={wide ? board.kpis.slice(0, NUMBERS) : board.kpis} />}
      {wide ? (
        <Box sx={{ flexGrow: 1, minHeight: 0, display: 'grid', gap: 2, gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`, gridTemplateRows: `repeat(${Math.ceil(charts.length / columns)}, minmax(0, 1fr))` }}>
          {charts.map((chart) => <SpecChart key={chart.id} spec={chart} height="fill" />)}
        </Box>
      ) : <ChartGrid charts={board.charts} />}
    </Box>
  );
}
