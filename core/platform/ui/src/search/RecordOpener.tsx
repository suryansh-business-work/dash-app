import { useEffect } from 'react';
import { recordApi, useApi } from '../api.ts';
import { usePortal } from '../context.ts';
import { recordsChanged } from '../engine/happened.ts';
import { notify } from '../feedback/notify.tsx';
import { useParam } from '../hooks.ts';
import { t } from '../i18n/texts.ts';
import { RecordDialog } from '../records/RecordDialog.tsx';
import type { PortalRecord } from '../types.ts';

/** The name of the address part that opens a record on any page: `?openRecord=<module>:<id>` (a result of the global search). */
export const OPEN_RECORD = 'openRecord';

/** Opens the record the address names above whatever page is open, so a search result lands on the record itself. */
export function RecordOpener() {
  const { definition, org, session } = usePortal();
  const [wanted, setWanted] = useParam(OPEN_RECORD);
  const at = wanted?.indexOf(':') ?? -1;
  const module = at > 0 ? definition.modules.find((m) => m.id === wanted!.slice(0, at)) : undefined;
  const id = at > 0 ? wanted!.slice(at + 1) : '';
  const found = useApi<PortalRecord>(module && id ? recordApi(org.slug, module.id, id) : null);
  const bad = !!wanted && (!module || !id);
  useEffect(() => {
    if (bad || found.error) {
      notify(t('That record cannot be opened. It may have been deleted, or it is not yours to see.'), 'warning');
      setWanted(null);
    }
  }, [bad, found.error, setWanted]);
  if (!module || !found.data) return null;
  return (
    <RecordDialog
      org={org.slug} module={module} record={found.data} apps={session.apps}
      onClose={() => setWanted(null)}
      onSaved={() => { setWanted(null); recordsChanged(module.id); }}
    />
  );
}
