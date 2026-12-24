/** The board's API (`../../server/src/tickets.rs`): tasks with a key, columns, sprints, milestones and the health of projects. */
import { msg, type PortalRecord, type Tone } from '@dashapp/platform-ui';

export type Column = { id: string; name: string; done: boolean };
export type Task = {
  id: string; version: number; key: string; title: string; type: string; priority: string; assignee: string | null; points: number | null; dueDate: string | null; labels: string[] | null;
  sprint: string | null; milestone: string | null; epic: string | null; status: string; estimateHours: number | null; column: string | null;
};
export type Sprint = {
  id: string; name: string; status: 'planned' | 'active' | 'completed'; startDate: string | null; endDate: string | null; goal: string | null; pointsPlanned: number | null; pointsDone: number | null;
};
export type Milestone = { id: string; name: string; status: string; dueDate: string | null };
export type Board = { project: string; columns: Column[]; sprints: Sprint[]; milestones: Milestone[]; tasks: Task[] };
export type BoardPage = { projects: Array<{ id: string; name: string; status: string }>; mayPlan: boolean; board: Board | null };
export type Comment = PortalRecord & { name: string };
export type TicketPage = { task: PortalRecord; comments: Comment[]; parts: Task[]; columns: Column[]; mayPlan: boolean };
export type Health = {
  id: string; name: string; client: string; status: string; score: number; level: 'good' | 'watch' | 'risk'; reasons: Array<{ code: string; n: number }>;
  tasks: number; done: number; progress: number; usedMs: number; budgetHours: number | null; openBugs: number; late: number; startDate: string; endDate: string; elapsed: number | null;
};

export const PRIORITY: Readonly<Record<string, Tone>> = { highest: 'bad', high: 'warn', medium: 'neutral', low: 'neutral', lowest: 'neutral' };
export const TYPE: Readonly<Record<string, Tone>> = { bug: 'bad', story: 'good', epic: 'info', task: 'neutral' };
export const SPRINT: Readonly<Record<Sprint['status'], [string, Tone]>> = { planned: [msg('Planned'), 'neutral'], active: [msg('Active'), 'good'], completed: [msg('Completed'), 'info'] };
export const LEVEL: Readonly<Record<Health['level'], [string, Tone]>> = { good: [msg('On track'), 'good'], watch: [msg('Keep an eye on it'), 'warn'], risk: [msg('At risk'), 'bad'] };

/** Points where somebody gave any, else the number of tasks. */
export function weigh(tasks: readonly Task[]): { done: number; all: number; points: boolean } {
  const points = tasks.some((task) => task.points);
  const sum = (of: readonly Task[]) => of.reduce((n, task) => n + (points ? task.points ?? 0 : 1), 0);
  return { done: sum(tasks.filter((task) => task.status === 'done')), all: sum(tasks), points };
}

export type Filter = { sprint: string; who: string; type: string; words: string };
/** The tasks a board shows. `sprint` is an id, `none` for the backlog, or everything when empty. */
export function shown(tasks: readonly Task[], { sprint, who, type, words }: Filter): Task[] {
  const text = words.trim().toLowerCase();
  return tasks.filter((task) => (sprint === '' || (task.sprint ?? 'none') === sprint)
    && (who === '' || task.assignee === who)
    && (type === '' || task.type === type)
    && (text === '' || [task.key, task.title, ...(task.labels ?? [])].some((part) => part.toLowerCase().includes(text))));
}
