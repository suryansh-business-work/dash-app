/** The addresses of the people a booking brings along; each gets the invite with the time, the place and their ticket. */
import { FormText } from '@dashapp/platform-ui';

export const FormInvites = ({ most }: Readonly<{ most?: number }>) => (
  <FormText
    name="invites" label="Guests to invite" multiline minRows={2} autoComplete="off"
    hint={`${most ? `Their email addresses, one on each line, at most ${most}.` : 'Their email addresses, one on each line.'} They get the invite once the booking is confirmed.`}
  />
);
