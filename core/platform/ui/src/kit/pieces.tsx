/** Small pieces most portal pages are built from: a button's work with a toast, what a load answered, a page frame, columns, and lists of lines. */
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { errorMessage, type ApiState } from '../api.ts';
import { notifyError, notifySuccess } from '../feedback/notify.tsx';
import { SectionHeader } from '../sections/SectionHeader.tsx';
import { Card, Loading, Problem } from './display.tsx';

/** Runs what a button started and says how it went. Resolves to whether it worked. */
export async function act(work: () => Promise<unknown>, done: string): Promise<boolean> {
  try {
    await work();
    notifySuccess(done);
    return true;
  } catch (error) {
    notifyError(errorMessage(error));
    return false;
  }
}

/** What a load answered, with the states in between. */
export function Loaded<T>({ state, children }: Readonly<{ state: ApiState<T>; children: (data: T) => ReactNode }>) {
  if (state.error) return <Problem error={state.error} retry={state.reload} />;
  return state.data ? <>{children(state.data)}</> : <Loading />;
}

/** A page: its header, then what it holds. */
export function Page({ title, description, actions, children }: Readonly<{ title: string; description?: string; actions?: ReactNode; children: ReactNode }>) {
  return <Stack spacing={2}><SectionHeader title={title} description={description} actions={actions} />{children}</Stack>;
}

/** Fields or cards next to each other where there is room. */
export const Side = ({ children, columns = 2 }: Readonly<{ children: ReactNode; columns?: number }>) => (
  <Box sx={{ display: 'grid', gap: 2, alignItems: 'start', gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: `repeat(${columns}, minmax(0, 1fr))` } }}>{children}</Box>
);

/** A list of lines, or what stands there while it has none. */
export function Lines({ title, empty, action, children }: Readonly<{ title: string; empty: string; action?: ReactNode; children: ReactNode[] }>) {
  return (
    <Card title={title} action={action}>
      {children.length > 0
        ? <Stack component="ul" aria-label={title} sx={{ listStyle: 'none', m: 0, p: 0, gap: 1.25 }}>{children}</Stack>
        : <Typography variant="body2" color="text.secondary">{empty}</Typography>}
    </Card>
  );
}

/** One line of such a list: what it is, a detail under it, and what can be done at its end. */
export function Line({ main, detail, end }: Readonly<{ main: ReactNode; detail?: ReactNode; end?: ReactNode }>) {
  return (
    <Stack component="li" direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
      <Box sx={{ flex: '1 1 200px', minWidth: 0, overflowWrap: 'anywhere' }}>
        <Typography variant="body2" component="div" sx={{ fontWeight: 600 }}>{main}</Typography>
        {detail && <Typography variant="body2" component="div" color="text.secondary">{detail}</Typography>}
      </Box>
      {end}
    </Stack>
  );
}
