/** Converts a display name to a lowercase, hyphen-separated folder name. */
export function toSlug(displayName: string): string {
  const words = displayName
    .normalize('NFKD')
    .replaceAll(/[̀-ͯ]/g, '')
    .toLowerCase()
    .split(/[^a-z0-9]/);
  return words.filter(Boolean).join('-');
}
