import { LocalizationProvider } from '@mui/x-date-pickers';
import { AdapterDateFns } from '@mui/x-date-pickers/AdapterDateFns';
import { format, formatDistanceToNow, isValid, parseISO, type Locale } from 'date-fns';
import { enIN, enUS, hi } from 'date-fns/locale';
import type { ReactNode } from 'react';
import { NO_FORMATS, type Formats } from '../server/account/formatRules.ts';

/** Picks the date-fns locale for the browser language (English (India), Hindi, or US English as the fallback). */
function browserLocale(): Locale {
  const language = navigator.language.toLowerCase();
  if (language.startsWith('hi')) return hi;
  if (language === 'en-in') return enIN;
  return enUS;
}

export const dateLocale = browserLocale();

/** Wraps the app so every MUI X date and time picker uses date-fns and the browser locale. */
export function DateProvider({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <LocalizationProvider dateAdapter={AdapterDateFns} adapterLocale={dateLocale}>
      {children}
    </LocalizationProvider>
  );
}

/** What the signed-in person chose in their profile. The auth provider sets it before the pages draw. */
let mine: Formats = NO_FORMATS;
export function setPersonFormats(formats: Formats | undefined): void {
  mine = formats ?? NO_FORMATS;
}

/** The same moment as the clocks in the person's time zone show it. */
function there(value: number | Date): Date {
  const date = new Date(value);
  if (!mine.timeZone || !isValid(date)) return date;
  const parts = new Intl.DateTimeFormat('en-US', { timeZone: mine.timeZone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' }).formatToParts(date);
  const of = (type: Intl.DateTimeFormatPartTypes) => Number(parts.find((part) => part.type === type)?.value);
  return new Date(of('year'), of('month') - 1, of('day'), of('hour'), of('minute'), of('second'));
}

const write = (date: Date, pattern: string) => format(date, pattern, { locale: dateLocale });

/** "15 Aug 1995" style date of a moment, in the viewer's locale or the format they chose. */
export function formatDate(value: number | Date): string {
  return write(there(value), mine.dateFormat || 'PP');
}

/** A calendar day (YYYY-MM-DD). It is the same day in every time zone. */
export function formatDay(day: string): string {
  return write(new Date(`${day}T00:00:00`), mine.dateFormat || 'PP');
}

/** Date and time, for example "15 Aug 1995, 10:30 AM". */
export function formatDateTime(value: number | Date): string {
  if (!mine.dateFormat && !mine.timeFormat) return write(there(value), 'PPp');
  return `${formatDate(value)}, ${write(there(value), mine.timeFormat || 'p')}`;
}

export function formatTime(value: number | Date): string {
  return write(there(value), mine.timeFormat || 'pp');
}

/** How a pattern reads, with an afternoon late in the year so that day, month and hours cannot be mixed up. */
export const sampleOf = (pattern: string): string => write(new Date(2026, 11, 31, 15, 5, 9), pattern);

/** "5 minutes ago" in the viewer's locale. */
export function formatRelative(value: number | Date): string {
  return formatDistanceToNow(value, { addSuffix: true, locale: dateLocale });
}

/** Converts a stored YYYY-MM-DD string to a Date for a picker, or null. */
export function isoToDate(value: string | null | undefined): Date | null {
  if (!value) return null;
  const date = parseISO(value);
  return isValid(date) ? date : null;
}

/** Converts a picker value to YYYY-MM-DD, or '' when empty. Invalid partial input is kept as text so validation can flag it. */
export function dateToIso(value: Date | null): string {
  if (!value) return '';
  return isValid(value) ? format(value, 'yyyy-MM-dd') : 'invalid';
}
