/** What the pages of the Realstate portal share: where their calls go, records to choose from, and small pieces of a page. */
import { formatMoney, Picker, StatusChip, useChoices, useDesk, useOptions, type Tone } from '@dashapp/platform-ui';

export { act, Line, Lines, Loaded, Page, Picker, send, Side, useDesk, useOptions } from '@dashapp/platform-ui';

const TONES: Readonly<Record<string, Tone>> = {
  available: 'good', held: 'warn', reserved: 'info', booked: 'info', sold: 'neutral', 'handed-over': 'good', blocked: 'bad',
  draft: 'neutral', approval: 'warn', approved: 'good', sent: 'info', rejected: 'bad', expired: 'bad', allotted: 'info', agreement: 'info', registered: 'good', possession: 'info',
  cancelled: 'bad', upcoming: 'neutral', due: 'warn', 'partly-paid': 'warn', paid: 'good', waived: 'neutral', received: 'warn', cleared: 'good', bounced: 'bad', refund: 'info',
};
export const tone = (value: string): Tone | undefined => TONES[value];

/** A record's choice (a status) as a coloured label, named as the organization names it. */
export function Choice({ module, field = 'status', value }: Readonly<{ module: string; field?: string; value: string }>) {
  const { label } = useChoices(module, field);
  return <StatusChip label={label(value)} tone={tone(value)} />;
}

export const money = (amount: number): string => formatMoney(amount);

/** The project a page shows: from the address (`?project=`), else the first one. */
export function useProject(section: string, all = false) {
  const desk = useDesk(section);
  const projects = useOptions('projects');
  const chosen = desk.query.get('project') ?? '';
  const project = chosen || (all ? '' : projects[0]?.value ?? '');
  const picker = <Picker label="Project" value={project} options={projects} onChange={(p) => desk.go(`?project=${p}`)} none={all ? 'All projects' : undefined} />;
  return { project, projects, picker };
}
