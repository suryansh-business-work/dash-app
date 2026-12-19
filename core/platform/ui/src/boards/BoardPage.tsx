import Skeleton from '@mui/material/Skeleton';
import Stack from '@mui/material/Stack';
import { useNavigate } from 'react-router-dom';
import { ChartGrid } from '../charts/SpecChart.tsx';
import { KpiTiles } from '../charts/KpiTiles.tsx';
import { sectionPath, usePortal } from '../context.ts';
import { Problem } from '../kit/display.tsx';
import { SectionHeader } from '../sections/SectionHeader.tsx';
import { BoardActions } from './BoardActions.tsx';
import { BoardScreen, BoardStatus } from './BoardScreen.tsx';
import { useBoard } from './useBoard.ts';

/** The page of a dashboard that an extension declares (`Extension::boards`): its figures, kept fresh, the TV view and links. */
export function BoardPage({ id, title, description }: Readonly<{ id: string; title: string; description: string }>) {
  const { board, error, reload } = useBoard(id);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={description} actions={<BoardActions id={id} name={title} />} />
      {board ? (
        <>
          <BoardStatus board={board} stale={error !== null} />
          <KpiTiles kpis={board.kpis} />
          <ChartGrid charts={board.charts} />
        </>
      ) : error ? <Problem error={error} retry={reload} /> : <Skeleton variant="rounded" height={320} />}
    </Stack>
  );
}

/** `/tv/:org/:board`: the same dashboard on a TV. */
export function TvPage({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const go = useNavigate();
  const { board, error, reload } = useBoard(id, true);
  if (board) return <BoardScreen org={org} board={board} stale={error !== null} onLeave={() => void go(sectionPath(org.slug, id))} />;
  return <Stack component="main" sx={{ p: 3 }}>{error ? <Problem error={error} retry={reload} /> : <Skeleton variant="rounded" height={480} />}</Stack>;
}
