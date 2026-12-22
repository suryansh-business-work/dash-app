/** The Uploads portal's own pages, by section id (`../../portal.json`). */
import type { CustomSections } from '@dashapp/platform-ui';
import { Files } from './Files.tsx';
import { Organizer } from './Organizer.tsx';
import { Presets } from './Presets.tsx';
import { Rules } from './Rules.tsx';
import { Storage } from './Storage.tsx';
import { Trash } from './Trash.tsx';
import { Upload } from './Upload.tsx';
import { UploadLinks } from './UploadLinks.tsx';

export const custom: CustomSections = { overview: Storage, files: Files, upload: Upload, links: UploadLinks, trash: Trash, organizer: Organizer, rules: Rules, presets: Presets };
