/** Which page an address opens: an organization's application page, the partners' side, or (null) the portal. */
export function pageOf(pathname: string): { apply: string } | 'partner' | null {
  const apply = /^\/apply\/([\w-]+)\/?$/.exec(pathname)?.[1];
  if (apply) return { apply };
  return /^\/partner(\/|$)/.test(pathname) ? 'partner' : null;
}
