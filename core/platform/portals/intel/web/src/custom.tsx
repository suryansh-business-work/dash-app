import type { CustomSections } from '@dashapp/platform-ui';
import { Ask } from './Ask.tsx';
import { Audit } from './Audit.tsx';
import { Library } from './Library.tsx';
import { Outside } from './Outside.tsx';
import { Records } from './Records.tsx';
import { Saved } from './Saved.tsx';
import { Search } from './Search.tsx';
import { Settings } from './Settings.tsx';
import { Sources } from './Sources.tsx';
import { Suggestions } from './Suggestions.tsx';
import { Usage } from './Usage.tsx';

/** Pages for the `custom` sections in portal.json; Ask stands in the place of the overview. */
export const custom: CustomSections = {
  overview: Ask,
  search: Search,
  saved: Saved,
  library: Library,
  suggestions: Suggestions,
  records: Records,
  sources: Sources,
  outside: Outside,
  usage: Usage,
  audit: Audit,
  settings: Settings,
};
