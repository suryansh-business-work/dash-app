const UNITS = ['bytes', 'KB', 'MB', 'GB', 'TB'];

/** 1536 is "1.5 KB". */
export function formatBytes(bytes: number): string {
  const step = bytes < 1 ? 0 : Math.min(Math.floor(Math.log2(bytes) / 10), UNITS.length - 1);
  return `${(bytes / 1024 ** step).toLocaleString(undefined, { maximumFractionDigits: 1 })} ${UNITS[step]}`;
}

export const inMegabytes = (bytes: number) => Math.round(bytes / 1024 ** 2 * 100) / 100;
