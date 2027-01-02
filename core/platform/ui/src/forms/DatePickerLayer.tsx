import Button from '@mui/material/Button';
import DialogActions from '@mui/material/DialogActions';
import Divider from '@mui/material/Divider';
import Popover from '@mui/material/Popover';
import Stack from '@mui/material/Stack';
import { AdapterDateFns } from '@mui/x-date-pickers/AdapterDateFns';
import { DateCalendar } from '@mui/x-date-pickers/DateCalendar';
import { LocalizationProvider } from '@mui/x-date-pickers/LocalizationProvider';
import { MultiSectionDigitalClock } from '@mui/x-date-pickers/MultiSectionDigitalClock';
import { format, isValid, parse } from 'date-fns';
import { useEffect, useState } from 'react';
import { t } from '../i18n/texts.ts';

/** What each kind of input holds: how its value is written, and how long that is. */
const KINDS = {
  date: { pattern: 'yyyy-MM-dd', length: 10 },
  'datetime-local': { pattern: "yyyy-MM-dd'T'HH:mm", length: 16 },
  time: { pattern: 'HH:mm', length: 5 },
  month: { pattern: 'yyyy-MM', length: 7 },
} as const;
type Kind = keyof typeof KINDS;
type Open = { input: HTMLInputElement; kind: Kind };

/** The value of an input as a date, or undefined when it holds none. */
export function readValue(value: string, kind: Kind): Date | undefined {
  const { pattern, length } = KINDS[kind];
  const date = parse(value.slice(0, length), pattern, new Date());
  return isValid(date) ? date : undefined;
}

/** Puts a value into an input as if the person had typed it, so that React and the form hear of it. */
function writeValue(input: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value);
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

type PickerProps = Open & { close: () => void };

/** The calendar, the clock or both. A day or a month is chosen with one press; anything with a time asks for OK. */
function Picker({ input, kind, close }: Readonly<PickerProps>) {
  const [chosen, setChosen] = useState<Date | null>(() => readValue(input.value, kind) ?? null);
  // What a clock starts from when the input is empty: now, on a whole five minutes.
  const [now] = useState(() => new Date(Math.ceil(Date.now() / 300_000) * 300_000));
  const min = readValue(input.min, kind);
  const max = readValue(input.max, kind);
  const timed = kind === 'time' || kind === 'datetime-local';
  const write = (date: Date | null) => {
    writeValue(input, date && isValid(date) ? format(date, KINDS[kind].pattern) : '');
    close();
  };
  const pick = (date: Date | null, state?: string) => {
    setChosen(date);
    if (!timed && state === 'finish') write(date);
  };
  return (
    <>
      <Stack direction={{ xs: 'column', sm: 'row' }} divider={<Divider flexItem orientation="vertical" />}>
        {kind !== 'time' && (
          <DateCalendar
            sx={{ flexShrink: 0 }} value={chosen} onChange={pick} referenceDate={now} minDate={min} maxDate={max}
            {...(kind === 'month' ? { views: ['year', 'month'] as const, openTo: 'month' as const } : {})}
          />
        )}
        {timed && <MultiSectionDigitalClock sx={{ flexShrink: 0, maxHeight: 336 }} value={chosen} onChange={setChosen} referenceDate={now} ampm />}
      </Stack>
      <DialogActions>
        <Button onClick={() => write(null)}>{t('Clear')}</Button>
        <Button onClick={close}>{t('Cancel')}</Button>
        {timed && <Button variant="contained" disabled={!chosen} onClick={() => write(chosen)}>{t('OK')}</Button>}
      </DialogActions>
    </>
  );
}

/** A date or time input a person may still change. */
function pickable(target: EventTarget | null): Open | null {
  if (!(target instanceof HTMLInputElement) || target.disabled || target.readOnly) return null;
  return Object.hasOwn(KINDS, target.type) ? { input: target, kind: target.type as Kind } : null;
}

/**
 * Shows the MUI calendar or clock for every date, date-and-time, time and month input of the page, in place of the
 * browser's own. The input stays as it is (typing into it works, and its value keeps its form), so no page has to
 * change. Mounted once, by `PortalApp`.
 */
export function DatePickerLayer() {
  const [open, setOpen] = useState<Open | null>(null);
  useEffect(() => {
    const onClick = (event: MouseEvent) => {
      const found = pickable(event.target);
      if (!found) return;
      event.preventDefault();
      setOpen(found);
    };
    document.addEventListener('click', onClick, true);
    return () => document.removeEventListener('click', onClick, true);
  }, []);
  if (!open) return null;
  const close = () => setOpen(null);
  return (
    <LocalizationProvider dateAdapter={AdapterDateFns}>
      <Popover open anchorEl={open.input} onClose={close} anchorOrigin={{ vertical: 'bottom', horizontal: 'left' }}>
        <Picker {...open} close={close} />
      </Popover>
    </LocalizationProvider>
  );
}
