/** How far back the counts reach: the server takes 7 to 400 days. */
export const PERIODS = [['7', 'Last 7 days'], ['30', 'Last 30 days'], ['90', 'Last 90 days'], ['180', 'Last 180 days'], ['400', 'Last 400 days']] as const;
