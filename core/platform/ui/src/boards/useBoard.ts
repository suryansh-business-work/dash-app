import { useMemo } from 'react';
import { useApi } from '../api.ts';
import { usePortal } from '../context.ts';
import { usePolling } from '../feedback/usePolling.ts';
import { translateSummary } from '../i18n/definition.ts';
import { boardPath, type BoardAnswer } from './api.ts';

/** A dashboard of the open organization, read again as often as its figures change. */
export function useBoard(id: string, whileHidden = false) {
  const { definition, org } = usePortal();
  const { data, error, reload } = useApi<BoardAnswer>(boardPath(org.slug, id));
  usePolling(reload, { intervalMs: (data?.every ?? 60) * 1000, whileHidden });
  const board = useMemo(() => data && { ...data, ...translateSummary(data, definition) }, [data, definition]);
  return { board, error, reload };
}
