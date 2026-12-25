/** What the pages of the Salon portal share: ways to pay, and how a status looks. */
import { RecordChoice, type Tone } from '@dashapp/platform-ui';

export const METHODS = [
  { value: 'cash', label: 'Cash' }, { value: 'upi', label: 'UPI' }, { value: 'card', label: 'Card' }, { value: 'online', label: 'Online' }, { value: 'other', label: 'Other' },
];

const TONES: Readonly<Record<string, Tone>> = {
  booked: 'info', confirmed: 'info', arrived: 'warn', 'in-service': 'warn', done: 'good', cancelled: 'bad', 'no-show': 'bad', paid: 'good', package: 'good', partly: 'warn', unpaid: 'warn',
  active: 'good', 'used-up': 'warn', draft: 'warn', approved: 'info',
};

/** A record's status as a coloured label. */
export const Choice = ({ module = 'appointments', ...props }: Readonly<{ module?: string; field?: string; value: unknown }>) => <RecordChoice module={module} tones={TONES} {...props} />;
