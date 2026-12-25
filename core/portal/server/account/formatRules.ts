/** How a person reads dates and times, without Zod, so the form can use it too. */

/** The patterns to choose from: the ones the Admin portal offers an organization (portals/admin settings.rs). */
export const DATE_FORMATS = ['', 'dd MMM yyyy', 'dd/MM/yyyy', 'MM/dd/yyyy', 'yyyy-MM-dd', 'EEE, dd MMM yyyy'] as const;
export const TIME_FORMATS = ['', 'HH:mm', 'hh:mm a', 'h:mm a', 'HH:mm:ss'] as const;

/** Empty: not chosen, so the browser and the organization decide. */
export type Formats = { timeZone: string; dateFormat: (typeof DATE_FORMATS)[number]; timeFormat: (typeof TIME_FORMATS)[number] };
export const NO_FORMATS: Formats = { timeZone: '', dateFormat: '', timeFormat: '' };
