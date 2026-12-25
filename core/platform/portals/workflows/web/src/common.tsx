/** Small pieces every page of this portal uses: words for states, times, saving with a message. */
import { errorMessage, formatDateTime, notifyError, notifySuccess, StatusChip, type Tone, MoreFields } from '@dashapp/platform-ui';
import AccountTree from '@mui/icons-material/AccountTree';
import AltRoute from '@mui/icons-material/AltRoute';
import CallMerge from '@mui/icons-material/CallMerge';
import Campaign from '@mui/icons-material/Campaign';
import DataObject from '@mui/icons-material/DataObject';
import Edit from '@mui/icons-material/Edit';
import FactCheck from '@mui/icons-material/FactCheck';
import FilterAlt from '@mui/icons-material/FilterAlt';
import Flag from '@mui/icons-material/Flag';
import HourglassEmpty from '@mui/icons-material/HourglassEmpty';
import Http from '@mui/icons-material/Http';
import Loop from '@mui/icons-material/Loop';
import PlayCircle from '@mui/icons-material/PlayCircle';
import Psychology from '@mui/icons-material/Psychology';
import QuestionMark from '@mui/icons-material/QuestionMark';
import Send from '@mui/icons-material/Send';
import SmartToy from '@mui/icons-material/SmartToy';
import Storage from '@mui/icons-material/Storage';
import AutoAwesome from '@mui/icons-material/AutoAwesome';
import Box from '@mui/material/Box';
import { useState, type ComponentType, type ReactNode } from 'react';
import { useLocation } from 'react-router-dom';
import Stack from '@mui/material/Stack';

const ICONS: Record<string, ComponentType<{ fontSize?: 'small' }>> = {
  start: PlayCircle, change_record: Storage, send_message: Send, run_workflow: AccountTree, ai_write: AutoAwesome, ai_decide: Psychology, agent: SmartToy,
  condition: QuestionMark, switch: AltRoute, loop: Loop, merge: CallMerge, delay: HourglassEmpty, set_values: DataObject, change_data: FilterAlt,
  http: Http, approval: FactCheck, notify: Campaign, finish: Flag,
};
export function KindIcon({ kind }: Readonly<{ kind: string }>) {
  const Icon = ICONS[kind] ?? Edit;
  return <Icon fontSize="small" />;
}

const STATUS: Record<string, [string, Tone]> = {
  // Workflows.
  draft: ['Draft', 'neutral'], live: ['Live', 'good'], paused: ['Paused', 'warn'],
  // Runs and steps.
  queued: ['In line', 'neutral'], running: ['Running', 'info'], waiting: ['Waiting', 'info'], succeeded: ['Succeeded', 'good'],
  failed: ['Failed', 'bad'], stopped: ['Stopped', 'neutral'], looping: ['Repeating', 'info'], again: ['Trying again', 'info'],
  // Questions and decisions.
  open: ['Open', 'info'], answered: ['Answered', 'good'], expired: ['Time is up', 'warn'], closed: ['Closed', 'neutral'],
  pending: ['To review', 'neutral'], right: ['Right', 'good'], wrong: ['Wrong', 'bad'],
};
export const statusOf = (status: string): [string, Tone] => STATUS[status] ?? [status, 'neutral'];
export function Status({ status }: Readonly<{ status: string }>) {
  const [label, tone] = statusOf(status);
  return <StatusChip label={label} tone={tone} />;
}

export const TRIGGERS: Record<string, string> = {
  hand: 'By hand', schedule: 'Schedule', event: 'Event', workflow: 'Another workflow', again: 'Run again', undo: 'Undo',
};
export const triggerOf = (trigger: string) => TRIGGERS[trigger] ?? trigger;

export const WAITS: Record<string, string> = {
  time: 'Waiting for its time', retry: 'Waits to try again', approval: 'Waiting for an answer', unsure: 'AI was not sure: waiting for a person',
  allow: 'Waiting for a yes to change this record', message: 'Waiting until it is sent', record: 'Waiting for the other portal',
  run: 'Waiting for the other workflow',
};

export const ENDED = ['succeeded', 'failed', 'stopped'];

export const when = (iso: string | null | undefined) => (iso ? formatDateTime(iso) : '—');
export const count = (n: number) => n.toLocaleString('en-US');
export const percent = (part: number, whole: number) => (whole ? `${Math.round((part * 100) / whole)}%` : '—');

/** Seconds as "4 s", "3 min" or "2 h 5 min". */
export function lasted(seconds: number | null): string {
  if (seconds === null) return '—';
  if (seconds < 90) return `${seconds} s`;
  const minutes = Math.round(seconds / 60);
  return minutes < 90 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

/** The id in `/o/<org>/<section>/<id>`, or ''. */
export const useOpened = () => decodeURIComponent(useLocation().pathname.split('/')[4] ?? '');

/** Runs one action at a time and says how it went. `act` gives the answer, or null after a failure. */
export function useAct() {
  const [busy, setBusy] = useState(false);
  const act = async <T,>(work: () => Promise<T>, done?: string): Promise<T | null> => {
    setBusy(true);
    try {
      const answer = await work();
      if (done) notifySuccess(done);
      return answer;
    } catch (error) {
      notifyError(errorMessage(error));
      return null;
    } finally {
      setBusy(false);
    }
  };
  return { busy, act };
}

/** Anything a step got or gave, readable. */
export function Data({ value, label }: Readonly<{ value: unknown; label: string }>) {
  return (
    <Box component="pre" aria-label={label} tabIndex={0} sx={{ m: 0, p: 1, maxHeight: 280, overflow: 'auto', borderRadius: 1, bgcolor: 'var(--dash-sunken)', fontSize: '0.8125rem', whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>
      {typeof value === 'string' ? value : JSON.stringify(value, null, 2)}
    </Box>
  );
}

export function Figures({ children }: Readonly<{ children: ReactNode }>) {
  return <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))', gap: 1 }}>{children}</Box>;
}

/** A table that scrolls sideways on a phone. */
export function Scroll({ children }: Readonly<{ children: ReactNode }>) {
  return <Box sx={{ overflowX: 'auto' }}>{children}</Box>;
}

/** A closed group of fields a form can be saved without. */
export function More({ title, children, open }: Readonly<{ title: string; children: ReactNode; open?: boolean }>) {
  return <MoreFields title={title} defaultExpanded={open}><Stack spacing={2.5}>{children}</Stack></MoreFields>;
}
