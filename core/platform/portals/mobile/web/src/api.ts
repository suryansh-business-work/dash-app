/** What the Mobile Apps portal's own API answers (`../../server/src`). */
import type { PortalRecord } from '@dashapp/platform-ui';

/** Apps in use, and their latest builds and releases, newest first. */
export type Studio = { apps: PortalRecord[]; builds: PortalRecord[]; releases: PortalRecord[] };
export type FileKind = 'apk' | 'aab' | 'ipa';
