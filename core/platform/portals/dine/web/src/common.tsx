/** What the pages of the Dine portal share: how a status looks, ways to pay, and the restaurant a page is about. */
import { Picker, RecordChoice, useDesk, useOptions, type FormOption, type Tone } from '@dashapp/platform-ui';

export const METHODS: FormOption[] = [
  { value: 'cash', label: 'Cash' }, { value: 'upi', label: 'UPI' }, { value: 'card', label: 'Card' }, { value: 'online', label: 'Online' }, { value: 'other', label: 'Other' },
];

const TONES: Readonly<Record<string, Tone>> = {
  placed: 'warn', accepted: 'info', preparing: 'info', ready: 'good', out: 'info', served: 'good', completed: 'good', cancelled: 'bad', free: 'good', busy: 'warn', cleaning: 'info', new: 'warn', done: 'good',
  paid: 'good', partly: 'warn', due: 'warn', refund: 'bad', booked: 'info', seated: 'good', 'no-show': 'bad',
};

/** A record's choice as a coloured label. */
export const Choice = ({ module = 'orders', ...props }: Readonly<{ module?: string; field?: string; value: unknown }>) => <RecordChoice module={module} tones={TONES} {...props} />;

/** The restaurant in the address (`?branch=`); empty is all of them. */
export function useBranch(section: string) {
  const desk = useDesk(section);
  const branches = useOptions('branches');
  const branch = desk.query.get('branch') ?? '';
  const picker = branches.length > 1 ? <Picker label="Restaurant" value={branch} none="Every restaurant" options={branches} onChange={(b) => desk.go(b && `?branch=${b}`)} /> : null;
  return { ...desk, branches, branch, picker };
}
