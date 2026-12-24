/**
 * One JSON line per entry on stdout/stderr, which Docker collects. Callers pass ids and codes only: never a page's
 * content, a chat message, a transcript, an address with a query or a credential.
 */
type Fields = Record<string, unknown>;

const line = (level: string, operation: string, fields: Fields): string =>
  JSON.stringify({ level, component: 'meeting-capture', operation, at: new Date().toISOString(), ...fields });

export const log = {
  info: (operation: string, fields: Fields = {}): void => {
    process.stdout.write(`${line('info', operation, fields)}\n`);
  },
  warn: (operation: string, fields: Fields = {}): void => {
    process.stderr.write(`${line('warn', operation, fields)}\n`);
  },
};

/** A link as it may be logged: no query string (an invite can carry a token), no credentials. */
export function safeUrl(url: string): string {
  try {
    const parsed = new URL(url);
    return `${parsed.origin}${parsed.pathname}`;
  } catch {
    return 'invalid-url';
  }
}

/** The kind of an error, never its message (which can quote a page or an address). */
export const errorName = (error: unknown): string => (error instanceof Error ? error.name : typeof error);
