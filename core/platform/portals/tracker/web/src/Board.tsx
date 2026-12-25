/** The board of a project: columns with cards that are dragged, or moved with a menu by keyboard. A task has its own address, `/board/WEB-14`. */
import {
  type CustomSections, Empty, formatDate, dates, errorMessage, Loaded, moduleApi, notifyError, notifySuccess, orgApi, Page, Picker, ScrollBox, StatusChip, t, tokens, useApi, useChoices, useDesk, useOrgStream,
  useParam, request, send, withQuery,
} from '@dashapp/platform-ui';
import AddIcon from '@mui/icons-material/Add';
import MoreVert from '@mui/icons-material/MoreVert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CardActionArea from '@mui/material/CardActionArea';
import Chip from '@mui/material/Chip';
import IconButton from '@mui/material/IconButton';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type FormEvent } from 'react';
import { ColumnsForm, TaskForm } from './BoardForms.tsx';
import { Ticket } from './Ticket.tsx';
import { type Board as BoardData, type BoardPage, type Column, PRIORITY, shown, type Task, TYPE, weigh } from './tickets.ts';

/** Type, priority, person, due day and points of a task, as chips. */
export function Facts({ task }: Readonly<{ task: Task }>) {
  const type = useChoices('tasks', 'type');
  const priority = useChoices('tasks', 'priority');
  const late = task.dueDate !== null && task.status !== 'done' && task.dueDate < dates.todayKey();
  return (
    <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap', mt: 0.75 }}>
      <StatusChip label={type.label(task.type)} tone={TYPE[task.type]} />
      {task.priority !== 'medium' && <StatusChip label={priority.label(task.priority)} tone={PRIORITY[task.priority]} />}
      {task.dueDate && <StatusChip label={late ? t('Late: {{day}}', { day: formatDate(task.dueDate) }) : formatDate(task.dueDate)} tone={late ? 'bad' : 'neutral'} />}
      {task.points !== null && <Chip size="small" variant="outlined" label={t('{{n}} points', { n: task.points })} />}
      {task.labels?.map((label) => <Chip key={label} size="small" variant="outlined" label={label} />)}
    </Stack>
  );
}

type CardProps = Readonly<{ task: Task; columns: readonly Column[]; onOpen: () => void; onMove: (to: string) => void; onDrag: (task: Task | null) => void }>;

function TaskCard({ task, columns, onOpen, onMove, onDrag }: CardProps) {
  const [menu, setMenu] = useState<HTMLElement | null>(null);
  return (
    <Paper
      variant="outlined" component="li" draggable sx={{ position: 'relative' }}
      onDragStart={(event) => { event.dataTransfer.setData('text/plain', task.key); onDrag(task); }} onDragEnd={() => onDrag(null)}
    >
      <CardActionArea onClick={onOpen} sx={{ p: 1.25, pr: 5 }}>
        <Typography variant="caption" color="text.secondary">{task.key}</Typography>
        <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{task.title}</Typography>
        <Facts task={task} />
        {task.assignee && <Typography variant="caption" component="p" color="text.secondary" noWrap sx={{ mt: 0.5 }}>{task.assignee}</Typography>}
      </CardActionArea>
      <IconButton aria-label={t('Move {{record}}', { record: task.key })} onClick={(event) => setMenu(event.currentTarget)} sx={{ position: 'absolute', top: 4, right: 4 }}><MoreVert fontSize="small" /></IconButton>
      <Menu anchorEl={menu} open={menu !== null} onClose={() => setMenu(null)}>
        {columns.filter((c) => c.id !== task.column).map((c) => <MenuItem key={c.id} onClick={() => { setMenu(null); onMove(c.id); }}>{t('Move to {{column}}', { column: c.name })}</MenuItem>)}
      </Menu>
    </Paper>
  );
}

function QuickAdd({ column, onAdd }: Readonly<{ column: Column; onAdd: (title: string) => Promise<void> }>) {
  const [title, setTitle] = useState('');
  const add = async (event: FormEvent) => {
    event.preventDefault();
    if (title.trim() === '') return;
    await onAdd(title.trim());
    setTitle('');
  };
  return <form onSubmit={(event) => void add(event)}><TextField fullWidth size="small" placeholder={t('Add a task')} value={title} onChange={(e) => setTitle(e.target.value)} slotProps={{ htmlInput: { 'aria-label': t('Add a task to {{column}}', { column: column.name }), maxLength: 200 } }} /></form>;
}

type Dialog = 'task' | 'columns' | null;

function Columns({ board, mayPlan, reload }: Readonly<{ board: BoardData; mayPlan: boolean; reload: () => void }>) {
  const desk = useDesk('board');
  const [sprint, setSprint] = useParam('sprint');
  const [who, setWho] = useParam('who');
  const [type, setType] = useParam('type');
  const [words, setWords] = useState('');
  const [dialog, setDialog] = useState<Dialog>(null);
  const [dragged, setDragged] = useState<Task | null>(null);
  const types = useChoices('tasks', 'type');
  const filter = { sprint: sprint ?? '', who: who ?? '', type: type ?? '', words };
  const tasks = shown(board.tasks, filter);
  const people = [...new Set(board.tasks.flatMap((x) => (x.assignee ? [x.assignee] : [])))].sort();
  const into = board.sprints.some((s) => s.id === sprint && s.status !== 'completed') ? { sprint } : {};
  const attempt = async (work: Promise<unknown>) => {
    try { await work; } catch (error) { notifyError(errorMessage(error)); }
    reload();
  };
  const move = (task: Task, column: string) => void attempt(send('POST', `${orgApi(desk.org)}/board/move`, { task: task.id, column }));
  const add = (column: Column) => (title: string) => attempt(request(moduleApi(desk.org, 'tasks'), {
    method: 'POST', body: { values: { title, project: board.project, column: column.id, status: column.done ? 'done' : 'open', type: 'task', priority: 'medium', ...into } },
  }));
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ gap: 1.5, flexWrap: 'wrap', alignItems: 'center' }}>
        <Picker label={t('Sprint')} value={filter.sprint} none={t('All')} options={[{ value: 'none', label: t('Backlog') }, ...board.sprints.map((s) => ({ value: s.id, label: s.name }))]} onChange={(v) => setSprint(v || null)} />
        <Picker label={t('Person')} value={filter.who} none={t('Everybody')} options={people.map((p) => ({ value: p, label: p }))} onChange={(v) => setWho(v || null)} />
        <Picker label={t('Type')} value={filter.type} none={t('All')} options={types.options} onChange={(v) => setType(v || null)} />
        <TextField size="small" type="search" label={t('Search')} value={words} onChange={(e) => setWords(e.target.value)} />
        <Box sx={{ flexGrow: 1 }} />
        {mayPlan && <Button color="inherit" onClick={() => setDialog('columns')}>{t('Columns')}</Button>}
        <Button variant="contained" color="inherit" startIcon={<AddIcon />} onClick={() => setDialog('task')}>{t('New task')}</Button>
      </Stack>
      <ScrollBox label={t('Board')} sx={{ display: 'grid', gridAutoFlow: 'column', gridAutoColumns: 'minmax(270px, 1fr)', gap: 1.5, pb: 1 }}>
        {board.columns.map((column) => {
          const cards = tasks.filter((x) => x.column === column.id);
          const sum = weigh(cards);
          return (
            <Box
              key={column.id} component="section" aria-label={`${column.name}: ${cards.length}`} onDragOver={(event) => { if (dragged) event.preventDefault(); }}
              onDrop={() => { if (dragged && dragged.column !== column.id) move(dragged, column.id); setDragged(null); }}
              sx={{ bgcolor: tokens.raised, border: 1, borderColor: dragged && dragged.column !== column.id ? 'primary.main' : 'divider', borderRadius: 1, p: 1, minHeight: 200 }}
            >
              <Stack direction="row" sx={{ alignItems: 'center', mb: 1, px: 0.5, gap: 1 }}>
                <Typography variant="subtitle2" component="h2" noWrap sx={{ flexGrow: 1 }}>{column.name}</Typography>
                {sum.points && <Typography variant="caption" color="text.secondary">{t('{{n}} points', { n: sum.all })}</Typography>}
                <Chip size="small" label={cards.length} />
              </Stack>
              <Stack component="ul" sx={{ listStyle: 'none', m: 0, p: 0, gap: 1, mb: 1 }}>
                {cards.map((task) => <TaskCard key={task.id} task={task} columns={board.columns} onOpen={() => desk.go(`/${task.key}`)} onMove={(to) => move(task, to)} onDrag={setDragged} />)}
              </Stack>
              <QuickAdd column={column} onAdd={add(column)} />
            </Box>
          );
        })}
      </ScrollBox>
      {dialog === 'task' && <TaskForm board={board} start={into} onClose={() => setDialog(null)} onSaved={() => { setDialog(null); reload(); }} />}
      {dialog === 'columns' && <ColumnsForm project={board.project} columns={board.columns} onClose={() => setDialog(null)} onSaved={() => { setDialog(null); reload(); }} />}
    </Stack>
  );
}

/** What a page about one project shows: which project, kept in the address, and its board as it is now. */
export function useBoard(section: string) {
  const desk = useDesk(section);
  const [project, setProject] = useParam('project');
  const state = useApi<BoardPage>(withQuery(`${orgApi(desk.org)}/board`, new URLSearchParams(project ? { project } : {}).toString()));
  useOrgStream({ record: state.reload }, { onResync: state.reload });
  const picker = (page: BoardPage) => page.board && (
    <Picker label={t('Project')} value={page.board.project} options={page.projects.map((p) => ({ value: p.id, label: p.name }))} onChange={setProject} />
  );
  return { desk, state, picker };
}

export const NoProject = () => <Empty>{t('There is no project for you yet. An owner or admin adds one under Projects.')}</Empty>;

function BoardOf({ title }: Readonly<{ title: string }>) {
  const { state, picker } = useBoard('board');
  return (
    <Page title={title} description={t('Drag a task to another column, or use its menu. The desktop app offers every task that is not done.')} actions={state.data && picker(state.data)}>
      <Loaded state={state}>{(page) => (page.board ? <Columns key={page.board.project} board={page.board} mayPlan={page.mayPlan} reload={state.reload} /> : <NoProject />)}</Loaded>
    </Page>
  );
}

export const Board: CustomSections[string] = ({ title }) => {
  const { parts, go } = useDesk('board');
  return parts[0] ? <Ticket named={parts[0]} onOpen={(key) => go(`/${key}`)} onGone={() => { notifySuccess(t('Task deleted.')); go(''); }} /> : <BoardOf title={title} />;
};
