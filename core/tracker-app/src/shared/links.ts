/** The only web addresses the app opens: the sign-in site and the portals, over https. */
export function isOurs(address: string): boolean {
  if (!URL.canParse(address)) return false;
  const { protocol, hostname, username, port } = new URL(address);
  return protocol === 'https:' && username === '' && port === '' && (hostname === 'dashapp.cloud' || hostname.endsWith('.dashapp.cloud'));
}

/** The page of a map with a pin. The service learns of the place only when the person opens it. */
export const mapOf = (latitude: number, longitude: number): string => `https://www.openstreetmap.org/?mlat=${latitude}&mlon=${longitude}#map=16/${latitude}/${longitude}`;
export const isMap = (address: string): boolean => /^https:\/\/www\.openstreetmap\.org\/\?mlat=-?[\d.]+&mlon=-?[\d.]+#map=16\/-?[\d.]+\/-?[\d.]+$/.test(address);

/**
 * Where a press on the support contact leads: the mail program, or a page of ours. Any other page is only shown as text,
 * because an organization could write whatever it likes there.
 */
export function supportTarget(support: string): string | null {
  const address = support.replace(/^mailto:/, '');
  if (/^[\w.+-]+@[\w-]+(\.[\w-]+)+$/.test(address)) return `mailto:${address}`;
  return isOurs(support) ? support : null;
}

export const supportLabel = (support: string): string => support.replace(/^(mailto:|https:\/\/)/, '').replace(/\/$/, '');
