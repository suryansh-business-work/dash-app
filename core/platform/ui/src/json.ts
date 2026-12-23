/** A portal's JSON text field (refunds, a payslip breakdown): parsed, or an empty list when absent or broken. */
export function jsonList<T>(raw: unknown): T[] {
  if (typeof raw !== 'string' || !raw.trim()) return [];
  try {
    const v: unknown = JSON.parse(raw);
    return Array.isArray(v) ? (v as T[]) : [];
  } catch {
    return [];
  }
}
