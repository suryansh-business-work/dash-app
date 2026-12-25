/** The form of an event, also of one that repeats: what, when, how many, the price and its rules. */
import {
  Card, Form, FormCheckboxes, FormDate, FormDateTime, FormFile, FormMoney, FormNumber, FormRows, FormSelect, FormSubmit, FormSwitch, FormText, msg, rules, useChoices, usePortal, useSchemaForm, y,
  type FileValue,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Plan, Question, Rule, TicketType } from '../api.ts';
import { Side, useOptions } from '../common.tsx';

const WEEK = [['mon', 'Monday'], ['tue', 'Tuesday'], ['wed', 'Wednesday'], ['thu', 'Thursday'], ['fri', 'Friday'], ['sat', 'Saturday'], ['sun', 'Sunday']].map(([value, label]) => ({ value: value!, label: label! }));
const PAYMENT = [{ value: 'none', label: 'No payment' }, { value: 'at-visit', label: 'Pay at the visit' }, { value: 'before', label: 'Pay before, or the place goes back' }];
const EVERY = [{ value: '', label: 'Only once' }, { value: 'day', label: 'Every day' }, { value: 'week', label: 'Every week' }, { value: 'month', label: 'Every month' }];

const KINDS = [{ value: 'text', label: 'A short text' }, { value: 'long', label: 'A long text' }, { value: 'choice', label: 'One of some choices' }, { value: 'tick', label: 'A box to tick' }];
/** What stands on the lines of a text, without the empty ones. */
const linesOf = (text: string): string[] => text.split('\n').map((l) => l.trim()).filter(Boolean);

type AskRow = Omit<Question, 'options'> & { options: string };
/** The questions as rows of the form. The plain lines of an older event become rows too. */
export const askRows = (plan: Pick<Plan, 'questions' | 'asks'>): AskRow[] => [
  ...linesOf(plan.questions).map((l) => ({ text: l.replace(/\s*\*+$/, ''), kind: 'text', options: '', needed: l.endsWith('*') })),
  ...plan.asks.map((a) => ({ ...a, options: a.options.join('\n') })),
];

export const eventSchema = y.object({
  title: rules.text(200).required('Give it a title.'),
  category: y.string().default(''),
  description: rules.text(8000),
  picture: y.mixed<FileValue[]>().required(),
  start: y.string().required('Choose when it starts.'),
  minutes: rules.whole(5, 20_160),
  place: y.string().default(''), leader: y.string().default(''), room: y.string().default(''),
  link: rules.url(),
  seats: rules.whole(1, 100_000),
  minGuests: rules.whole(0, 100_000)
    .test('fits', msg('Not more than there are places.'), (least, { parent }) => !(least > (parent as Plan).seats)),
  maxGuests: rules.whole(1, 100),
  price: rules.money().required('Enter 0 when it is free.'),
  types: y.array(y.object({
    id: y.string().default(''), name: rules.text(100).required('Give it a name.'), note: rules.text(500), price: rules.money().required('Enter 0 when it is free.'), seats: rules.whole(1, 100_000), on: y.boolean().required(),
  })).required(),
  cost: rules.money(),
  payment: y.string().required(),
  closesHours: rules.whole(0, 2160),
  policy: y.string().default(''),
  asks: y.array(y.object({
    text: rules.text(300).required('Write the question.'), kind: y.string().required(), needed: y.boolean().required(),
    options: y.string().default('').when('kind', { is: 'choice', then: (s) => s.test('some', msg('Write at least 2 choices, one on each line.'), (typed) => linesOf(typed).length > 1) }),
  })).required(),
  prepare: rules.text(2000),
  approval: y.boolean().required(),
  public: y.boolean().required(),
  unlisted: y.boolean().required(),
  linkName: y.string().trim().default('').matches(/^([a-z0-9][a-z0-9-]{1,58}[a-z0-9])?$/, msg('Use 3 to 60 small letters, digits and hyphens, such as launch-party.')),
  every: y.string().default(''),
  interval: rules.whole(1, 52),
  weekdays: y.array(y.string().required()).required(),
  until: rules.day().when('start', ([start], s) => s.test('after', msg('Use a day after the first one.'), (day) => !day || day >= String(start).slice(0, 10))),
});

const NEW = {
  title: '', category: '', description: '', start: '', minutes: 60, place: '', leader: '', room: '', link: '', seats: 10, minGuests: 0, maxGuests: 4, price: 0, cost: 0, payment: 'at-visit', closesHours: 0, policy: '',
  prepare: '', public: true, approval: false, unlisted: false, linkName: '', types: [] as TicketType[],
};

type Props = Readonly<{
  plan?: Plan;
  picture?: FileValue;
  /** Asks whether it repeats. */
  repeats?: boolean;
  /** It is the plan of many dates, which cannot share one link. */
  many?: boolean;
  submit: string;
  onSave: (plan: Plan, rule: Rule | null) => Promise<unknown>;
  onCancel: () => void;
}>;

export function EventForm({ plan, picture, repeats = false, many = false, submit, onSave, onCancel }: Props) {
  const { definition } = usePortal();
  const image = definition.modules.find((m) => m.id === 'events')!.fields.find((f) => f.key === 'image')!;
  const categories = useChoices('events', 'category');
  const places = useOptions('places', { active: 'true' });
  const leaders = useOptions('resources', { kind: 'person', active: 'true' });
  const rooms = useOptions('resources', { kind: 'room', active: 'true' });
  const policies = useOptions('policies');
  const { image: _, questions, asks, ...known } = plan ?? { ...NEW, image: '', questions: '', asks: [] };
  const text = (n: number) => String(n);
  const form = useSchemaForm(eventSchema, {
    defaultValues: {
      ...known, minutes: text(known.minutes), seats: text(known.seats), minGuests: text(known.minGuests), maxGuests: text(known.maxGuests), price: text(known.price), cost: text(known.cost), closesHours: text(known.closesHours),
      types: known.types.map((t) => ({ ...t, price: text(t.price), seats: text(t.seats) })), asks: askRows({ questions, asks }), picture: picture ? [picture] : [], every: '', interval: '1', weekdays: [] as string[], until: '',
    },
    onSubmit: async ({ picture: files, every, interval, weekdays, until, linkName, asks: rows, ...rest }) => {
      const rule = every ? { every, interval, weekdays: every === 'week' ? weekdays : [], until } : null;
      const asked = rows.map((a) => ({ ...a, options: a.kind === 'choice' ? linesOf(a.options) : [] }));
      await onSave({ ...rest, cost: rest.cost ?? 0, questions: '', asks: asked, linkName: every ? '' : linkName, image: files[0]?.id ?? '' }, rule);
    },
  });
  const [every, online, types, shown, rows] = form.watch(['every', 'link', 'types', 'public', 'asks']);
  return (
    <Form form={form} label={submit}>
      <Card title="What">
        <Stack spacing={2}>
          <Side>
            <FormText name="title" label="Title" required />
            <FormSelect name="category" label="Category" none="No category" options={categories.offered(known.category)} />
          </Side>
          <FormText name="description" label="Description" multiline minRows={4} />
          <FormFile name="picture" label="Picture" accept={image.accept} maxSizeMb={image.maxSizeMb} />
        </Stack>
      </Card>
      <Card title="When and where">
        <Stack spacing={2}>
          <Side>
            <FormDateTime name="start" label="Starts" required hint="As the clock shows it where it happens." />
            <FormNumber name="minutes" label="How long (minutes)" required />
          </Side>
          {repeats && (
            <Side>
              <FormSelect name="every" label="Repeats" options={EVERY} />
              {every && <FormNumber name="interval" label={`Every how many ${every}s`} required />}
              {every && <FormDate name="until" label="Last day" hint="Empty: it goes on." />}
              {every === 'week' && <FormCheckboxes name="weekdays" label="On these days" hint="None: the weekday of the first one." options={WEEK} />}
            </Side>
          )}
          <Side columns={3}>
            <FormSelect name="place" label="Place" none="No place" options={places} />
            <FormSelect name="leader" label="Led by" none="Nobody" options={leaders} hint="They cannot be booked at that time." />
            <FormSelect name="room" label="Room" none="No room" options={rooms} />
          </Side>
          <FormText name="link" label="Link to join online" type="url" hint={online ? 'Only people whose booking is confirmed get it.' : undefined} />
        </Stack>
      </Card>
      <Card title="Places and price">
        <Stack spacing={2}>
          <Side columns={3}>
            <FormNumber name="seats" label="Places" required />
            <FormNumber name="maxGuests" label="Most people in one booking" required />
            <FormNumber name="minGuests" label="People it needs" required hint="With fewer when booking closes it is cancelled and everyone gets their money back. 0: no such rule." />
            {types.length === 0 && <FormMoney name="price" label="Price per person" required />}
            <FormMoney name="cost" label="What it costs you" hint="The room, the teacher, the material. Only your team sees it." />
            <FormSelect name="payment" label="Payment" options={PAYMENT} />
            <FormNumber name="closesHours" label="Booking closes (hours before)" required />
          </Side>
          <FormSelect name="policy" label="Cancellation rules" none="The standard ones" options={policies} />
        </Stack>
      </Card>
      <Card title="Kinds of tickets">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>Early bird, regular, VIP: each with its own price and number. Without any, everybody pays the price above.</Typography>
        <FormRows<Record<string, unknown>> name="types" label="Ticket" addLabel="Add a ticket" newRow={() => ({ id: '', name: '', note: '', price: '0', seats: '10', on: true })} reorderable>
          {(nameOf) => (
            <Stack spacing={2}>
              <Side columns={3}>
                <FormText name={nameOf('name')} label="Name of the ticket" required />
                <FormMoney name={nameOf('price')} label="Price" required />
                <FormNumber name={nameOf('seats')} label="How many" required hint="The places of the event stay the limit for all of them together." />
              </Side>
              <FormText name={nameOf('note')} label="What is in it" />
              <FormSwitch name={nameOf('on')} label="On sale" />
            </Stack>
          )}
        </FormRows>
      </Card>
      <Card title="Questions on the booking form">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>Name, phone and a note are always asked.</Typography>
        <FormRows<AskRow> name="asks" label="Question" addLabel="Add a question" newRow={() => ({ text: '', kind: 'text', options: '', needed: false })} max={30} reorderable>
          {(nameOf, i) => (
            <Stack spacing={2}>
              <Side>
                <FormText name={nameOf('text')} label="Question" required />
                <FormSelect name={nameOf('kind')} label="Answer" options={KINDS} />
              </Side>
              {rows[i]?.kind === 'choice' && <FormText name={nameOf('options')} label="Choices" multiline minRows={2} required hint="One on each line." />}
              <FormSwitch name={nameOf('needed')} label="An answer is needed" />
            </Stack>
          )}
        </FormRows>
      </Card>
      <Card title="For the people who come">
        <Stack spacing={2}>
          <FormText name="prepare" label="Good to know" multiline minRows={2} hint="Goes into the confirmation and the reminder." />
          <FormSwitch name="public" label="On the booking page" />
          <FormSwitch name="approval" label="You approve each booking" hint="People send a request and hear from you. Their places are kept until you say yes or no." />
          {shown && <FormSwitch name="unlisted" label="Only for people with the link" hint="No list shows it. Whoever has the link can open and book it." />}
          {shown && !many && !every && <FormText name="linkName" label="Name in the link" hint="Such as launch-party. Empty: the usual link. A new name ends the old link." />}
        </Stack>
      </Card>
      <Stack direction="row" sx={{ gap: 1 }}>
        <FormSubmit>{submit}</FormSubmit>
        <Button color="inherit" onClick={onCancel}>Cancel</Button>
      </Stack>
    </Form>
  );
}
